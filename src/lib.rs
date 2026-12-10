//! Litematica pour Sunrise. Toute la logique indépendante du jeu est dans `litematica-core` ;
//! ce fichier ne fait que brancher les hooks.
mod state;

use std::sync::{Arc, Mutex};

use mod_api::{
    BlockMetadata, BlockState as GameState, LevelRef, ClientHost, ClientLevelLoadEvent, ClientLevelUnloadEvent, ClientTickPostEvent, Command,
    CommandArgumentValue, Hooks, LightCoords, ModelInstance, ModelRef, RenderAssets,
    StateConstraint, Text, WorldDepth, WorldDrawContext, WorldLine, WorldRenderView,
};

use litematica_core::position::{ChunkPos, Pos};
use litematica_core::verifier::WorldView;
use litematica_core::BlockState;
use state::{State, load_into};

/// Convertit un état du jeu en état du noyau (nom + propriétés triées).
fn to_core_state(meta: &dyn BlockMetadata, state: GameState) -> Option<BlockState> {
    let mut out = BlockState::new(meta.name(state.block()).ok()?);
    state
        .visit_properties(meta, &mut |k, v| out.properties.push((k.to_string(), v.to_string())))
        .ok()?;
    Some(out)
}

/// Le monde client vu par le vérificateur : seuls les chunks reçus du serveur sont lisibles.
struct ClientWorld<'a> {
    host: &'a dyn ClientHost,
    level: LevelRef,
}

impl WorldView for ClientWorld<'_> {
    fn block_at(&self, pos: Pos) -> Option<BlockState> {
        let st = self.host.level_block_state(self.level, pos)?;
        to_core_state(&self.host.block_states(), st)
    }

    /// `chunk_loaded` n'existe que côté serveur : on sonde un bloc à y = 0, valide dans les
    /// dimensions vanilla (une dimension personnalisée sans y = 0 serait vue comme non chargée).
    fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool {
        self.host.level_block_state(self.level, [chunk.x * 16, 0, chunk.z * 16]).is_some()
    }
}

#[derive(Default)]
struct Mod {
    state: Arc<Mutex<State<ModelRef>>>,
}

/// Résout un état du schéma en modèle du jeu. Les blocs inconnus ou sans modèle donnent `None`.
fn resolve_model(
    meta: &dyn BlockMetadata,
    assets: &dyn RenderAssets,
    state: &BlockState,
) -> Option<ModelRef> {
    let key = meta.key(&state.name)?;
    let constraints: Vec<StateConstraint> = state
        .properties
        .iter()
        .map(|(k, v)| StateConstraint::new(k.clone(), v.clone()))
        .collect();
    let game: GameState = GameState::of(meta, key, &constraints).ok()?;
    assets.block_state_model(game).ok()
}

/// Les modèles sont périmés après un rechargement des ressources : on les résout de nouveau.
fn instances(batch: &litematica_core::ghost::GhostBatch<ModelRef>, color: u32) -> Vec<ModelInstance> {
    batch
        .positions
        .iter()
        .map(|p| {
            ModelInstance::new(
                [p[0] as f64, p[1] as f64, p[2] as f64],
                [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                0xFFFF_FFFF,
                LightCoords::FULL_BRIGHT,
                mod_api::Overlay::NONE,
            )
            .with_color(color)
        })
        .collect()
}

fn say(host: &mut dyn ClientHost, msg: String) {
    let _ = host.chat_line(Text::literal(format!("[Litematica] {msg}")));
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn register_client_commands(
        &self,
        _: &mut dyn ClientHost,
        event: &mut mod_api::RegisterClientCommandsEvent<'_>,
    ) {
        let commands = &mut event.commands;
        let st = self.state.clone();
        commands.push((
            Command::new("litematica load <name:word>").executes_client(move |host, inv| {
                let Some(CommandArgumentValue::String(name)) = inv.argument("name") else {
                    return None;
                };
                let origin = [
                    inv.position[0].floor() as i32,
                    inv.position[1].floor() as i32,
                    inv.position[2].floor() as i32,
                ];
                let dir = host.config_dir().to_path_buf();
                let resolved = {
                    let meta = host.block_states();
                    let assets = host.render_assets();
                    let mut guard = st.lock().ok()?;
                    guard.ensure_config(&dir);
                    load_into(&mut guard, |s| resolve_model(&meta, assets, s), &dir, name, origin)
                };
                match resolved {
                    Ok(msg) => {
                        say(host, msg);
                        Some(1)
                    }
                    Err(e) => {
                        say(host, e);
                        None
                    }
                }
            }),
        ));
        let st = self.state.clone();
        commands.push((
            Command::new("litematica verify start").executes_client(move |host, _| {
                match st.lock().ok()?.start_verifier() {
                    Ok(()) => say(host, "vérification lancée".into()),
                    Err(e) => say(host, e),
                }
                Some(1)
            }),
        ));
        let st = self.state.clone();
        commands.push((
            Command::new("litematica verify stop").executes_client(move |host, _| {
                st.lock().ok()?.verifier = None;
                say(host, "vérification arrêtée".into());
                Some(1)
            }),
        ));
        let st = self.state.clone();
        commands.push((
            Command::new("litematica verify status").executes_client(move |host, _| {
                let msg = match st.lock().ok()?.verifier.as_mut() {
                    None => "aucune vérification en cours".to_string(),
                    Some(v) => {
                        let s = v.current_status();
                        format!(
                            "{:?} : {}/{} chunks, {}/{} blocs corrects",
                            s.status, s.processed_chunks, s.total_chunks, s.correct_blocks, s.total_blocks
                        )
                    }
                };
                say(host, msg);
                Some(1)
            }),
        ));
        for (name, corner) in [("litematica pos1", 1u8), ("litematica pos2", 2u8)] {
            let st = self.state.clone();
            commands.push((Command::new(name).executes_client(
                move |host, inv| {
                    let p = [
                        inv.position[0].floor() as i32,
                        inv.position[1].floor() as i32,
                        inv.position[2].floor() as i32,
                    ];
                    match st.lock().ok()?.set_selection_corner(corner, p) {
                        Ok(()) => say(host, format!("coin {corner} en [{}, {}, {}]", p[0], p[1], p[2])),
                        Err(e) => say(host, e),
                    }
                    Some(1)
                },
            )));
        }
        let st = self.state.clone();
        commands.push((
            Command::new("litematica capture <name:word>").executes_client(move |host, inv| {
                let Some(CommandArgumentValue::String(name)) = inv.argument("name") else {
                    return None;
                };
                let msg = {
                    let mut guard = st.lock().ok()?;
                    let dir = host.config_dir().to_path_buf();
                    guard.ensure_config(&dir);
                    match guard.dimension.as_deref().and_then(|d| host.level(d)) {
                        None => Err("aucun monde ouvert".to_string()),
                        Some(level) => state::capture_to_file(
                            &guard.selection,
                            &ClientWorld { host, level },
                            &dir,
                            name,
                        ),
                    }
                };
                say(host, msg.unwrap_or_else(|e| e));
                Some(1)
            }),
        ));
        for (name, skip_air) in [("litematica paste", true), ("litematica paste all", false)] {
            let st = self.state.clone();
            commands.push((Command::new(name).executes_client(
                move |host, _| {
                    let dir = host.config_dir().to_path_buf();
                    let msg = {
                        let mut g = st.lock().ok()?;
                        g.ensure_config(&dir);
                        g.queue_paste(skip_air).unwrap_or_else(|e| e)
                    };
                    say(host, msg);
                    Some(1)
                },
            )));
        }
        let st = self.state.clone();
        commands.push((
            Command::new("litematica paste cancel").executes_client(move |host, _| {
                st.lock().ok()?.paste_queue.clear();
                say(host, "collage annulé".into());
                Some(1)
            }),
        ));
        let st = self.state.clone();
        commands.push((
            Command::new("litematica clear").executes_client(move |host, _| {
                st.lock().ok()?.placements.clear();
                say(host, "tous les placements ont été retirés".into());
                Some(1)
            }),
        ));
        let st = self.state.clone();
        commands.push((
            Command::new("litematica list").executes_client(move |host, _| {
                let lines = st.lock().ok()?.describe();
                for l in lines {
                    say(host, l);
                }
                Some(1)
            }),
        ));
    }

    fn client_level_load(&self, _: &mut dyn ClientHost, event: &mut ClientLevelLoadEvent<'_>) {
        if let Ok(mut st) = self.state.lock() {
            st.dimension = Some(event.dimension.to_string());
        }
    }

    fn client_level_unload(&self, _: &mut dyn ClientHost, _: &mut ClientLevelUnloadEvent<'_>) {
        if let Ok(mut st) = self.state.lock() {
            st.dimension = None;
            st.verifier = None;
        }
    }

    /// Fait avancer le vérificateur d'un pas par tick, comme le `SchematicVerifier` Java.
    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let Ok(mut st) = self.state.lock() else { return };
        if let Some(level) = st.dimension.as_deref().and_then(|d| host.level(d)) {
            st.tick_verifier(&ClientWorld { host: &*host, level });
        }
        // Collage par commandes : le serveur refuse sans droits d'opérateur.
        for cmd in st.take_paste_batch() {
            if let Err(e) = host.send_chat(&cmd) {
                st.paste_queue.clear();
                say(host, format!("collage interrompu : {e}"));
                break;
            }
        }
    }

    fn client_resources_reloaded(&self, host: &mut dyn ClientHost, _: &mut mod_api::ClientResourcesReloadedEvent) {
        let meta = host.block_states();
        let assets = host.render_assets();
        if let Ok(mut st) = self.state.lock() {
            for l in &mut st.placements {
                l.rebuild_batches(|s| resolve_model(&meta, assets, s));
            }
        }
    }

    /// Contours des sous-régions de chaque placement chargé (équivalent de l'affichage des boîtes).
    fn submit_custom_geometry(&self, view: &WorldRenderView<'_>, draw: &mut dyn WorldDrawContext) {
        let Ok(mut state) = self.state.lock() else { return };
        let eye = view.camera_entity_eye.unwrap_or([0.0; 3]);
        let mut segments = state.outline_segments();
        segments.extend(state.verifier_segments(eye));
        let lines: Vec<WorldLine> = segments
            .into_iter()
            .map(|(a, b, color)| WorldLine::new(a, b, color, 2.0, WorldDepth::Tested))
            .collect();
        if !lines.is_empty() {
            let _ = draw.lines(&lines);
        }
        if !state.config.render_ghost {
            return;
        }
        let color = state.config.ghost_color();
        for l in &state.placements {
            for batch in &l.batches {
                let _ = draw.draw_model_instances(batch.model, &instances(batch, color));
            }
        }
    }
}
