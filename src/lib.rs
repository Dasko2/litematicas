//! Litematica pour Sunrise. Toute la logique indépendante du jeu est dans `litematica-core` ;
//! ce fichier ne fait que brancher les hooks.
mod state;

use std::sync::{Arc, Mutex};

use mod_api::{
    BlockMetadata, BlockState as GameState, ClientHost, ClientReloadHost, Command,
    CommandArgumentValue, Hooks, LightCoords, ModelInstance, ModelRef, RenderAssets,
    StateConstraint, Text, WorldDepth, WorldDrawContext, WorldLine, WorldRenderView,
};

use litematica_core::BlockState;
use state::{State, load_into};

/// Opacité du fantôme (alpha de la couleur de tracé, 0xAARRGGBB).
const GHOST_COLOR: u32 = 0x99FF_FFFF;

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
fn instances(batch: &litematica_core::ghost::GhostBatch<ModelRef>) -> Vec<ModelInstance> {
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
            .with_color(GHOST_COLOR)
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
        commands: &mut Vec<mod_api::Answered<mod_api::ClientCommandRegistration>>,
    ) {
        let st = self.state.clone();
        commands.push(mod_api::Answered::new(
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
        commands.push(mod_api::Answered::new(
            Command::new("litematica clear").executes_client(move |host, _| {
                st.lock().ok()?.placements.clear();
                say(host, "tous les placements ont été retirés".into());
                Some(1)
            }),
        ));
        let st = self.state.clone();
        commands.push(mod_api::Answered::new(
            Command::new("litematica list").executes_client(move |host, _| {
                let lines = st.lock().ok()?.describe();
                for l in lines {
                    say(host, l);
                }
                Some(1)
            }),
        ));
    }

    fn client_resources_reloaded(&self, host: &dyn ClientReloadHost) {
        let meta = host.block_states();
        let assets = host.render_assets();
        if let Ok(mut st) = self.state.lock() {
            for l in &mut st.placements {
                l.rebuild_batches(|s| resolve_model(&meta, assets, s));
            }
        }
    }

    /// Contours des sous-régions de chaque placement chargé (équivalent de l'affichage des boîtes).
    fn submit_custom_geometry(&self, _view: &WorldRenderView<'_>, draw: &mut dyn WorldDrawContext) {
        let Ok(state) = self.state.lock() else { return };
        let lines: Vec<WorldLine> = state
            .outline_segments()
            .into_iter()
            .map(|(a, b, color)| WorldLine::new(a, b, color, 2.0, WorldDepth::Tested))
            .collect();
        if !lines.is_empty() {
            let _ = draw.lines(&lines);
        }
        for l in &state.placements {
            for batch in &l.batches {
                let _ = draw.draw_model_instances(batch.model, &instances(batch));
            }
        }
    }
}
