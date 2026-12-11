//! Litematica pour Sunrise. Toute la logique indépendante du jeu est dans `litematica-core` ;
//! ce fichier ne fait que brancher les hooks.
mod state;

use std::sync::{Arc, Mutex};

use mod_api::*;

use litematica_core::position::{ChunkPos, Pos};
use litematica_core::verifier::WorldView;
use litematica_core::BlockState;
use state::{State, load_into};

/// Convertit `minecraft:x[k=v,...]` (forme de `/setblock`) en état du noyau.
fn parse_state(text: &str) -> BlockState {
    let (name, props) = text.split_once('[').unwrap_or((text, ""));
    let mut out = BlockState::new(name);
    out.properties = props
        .trim_end_matches(']')
        .split(',')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    out
}

/// Le monde client vu par le vérificateur : seuls les chunks reçus du serveur sont lisibles.
struct ClientWorld<'a> {
    host: &'a dyn ClientHost,
    level: LevelRef,
}

impl WorldView for ClientWorld<'_> {
    fn block_at(&self, pos: Pos) -> Option<BlockState> {
        let st = self.host.level_block_state(self.level, pos)?;
        Some(parse_state(&self.host.block_state_string(st)?))
    }

    /// `chunk_loaded` n'existe que côté serveur : on sonde un bloc à y = 0, valide dans les
    /// dimensions vanilla (une dimension personnalisée sans y = 0 serait vue comme non chargée).
    fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool {
        self.host.level_block_state(self.level, [chunk.x * 16, 0, chunk.z * 16]).is_some()
    }
}

#[derive(Default)]
struct Mod {
    state: Arc<Mutex<State<u32>>>,
}

/// Couleur RGB du fantôme : la couleur de carte du bloc (le SDK ne donne pas de modèle dessinable
/// pour un état de bloc). `None` pour un bloc inconnu du jeu.
fn ghost_rgb(host: &dyn ClientHost, state: &BlockState) -> Option<u32> {
    let mut text = state.name.clone();
    if !state.properties.is_empty() {
        let props: Vec<String> = state.properties.iter().map(|(k, v)| format!("{k}={v}")).collect();
        text = format!("{text}[{}]", props.join(","));
    }
    let game = host.block_state_id(&text)?;
    let facts = host.block_states();
    let [r, g, b, _] = facts
        .map_color(game)
        .and_then(|c| facts.map_color_rgba(c))
        .filter(|c| c[3] > 0)
        .unwrap_or([200, 200, 200, 255]);
    Some(u32::from_be_bytes([0, r, g, b]))
}

fn say(host: &mut dyn ClientHost, msg: String) {
    let _ = host.chat_line(Text::literal(format!("[Litematica] {msg}")));
}

const USAGES: &[&str] = &[
    "litematica load <name:word>",
    "litematica verify start",
    "litematica verify stop",
    "litematica verify status",
    "litematica pos1",
    "litematica pos2",
    "litematica capture <name:word>",
    "litematica paste",
    "litematica paste all",
    "litematica paste cancel",
    "litematica clear",
    "litematica list",
];

/// Bloc occupé par le joueur local.
fn player_block(host: &dyn ClientHost) -> Option<[i32; 3]> {
    let p = host.local_player()?.entity().position(host)?;
    Some(p.map(|a| a.floor() as i32))
}

impl Mod {
    /// Exécute `/litematica <args>` et renvoie les lignes à afficher.
    fn run(&self, host: &dyn ClientHost, args: &[&str]) -> Result<Vec<String>, String> {
        let mut st = self.state.lock().map_err(|e| e.to_string())?;
        let dir = host.instance_dir().join("config");
        st.ensure_config(&dir);
        let msg = match args {
            ["load", name] => {
                let origin = player_block(host).ok_or("joueur introuvable")?;
                load_into(&mut st, |s| ghost_rgb(host, s), &dir, name, origin)?
            }
            ["verify", "start"] => {
                st.start_verifier()?;
                "vérification lancée".into()
            }
            ["verify", "stop"] => {
                st.verifier = None;
                "vérification arrêtée".into()
            }
            ["verify", "status"] => match st.verifier.as_mut() {
                None => "aucune vérification en cours".into(),
                Some(v) => {
                    let s = v.current_status();
                    format!(
                        "{:?} : {}/{} chunks, {}/{} blocs corrects",
                        s.status, s.processed_chunks, s.total_chunks, s.correct_blocks, s.total_blocks
                    )
                }
            },
            [corner @ ("pos1" | "pos2")] => {
                let n = if *corner == "pos1" { 1 } else { 2 };
                let p = player_block(host).ok_or("joueur introuvable")?;
                st.set_selection_corner(n, p)?;
                format!("coin {n} en [{}, {}, {}]", p[0], p[1], p[2])
            }
            ["capture", name] => {
                let level = st.dimension.as_deref().and_then(|d| host.level(d)).ok_or("aucun monde ouvert")?;
                state::capture_to_file(&st.selection, &ClientWorld { host, level }, &dir, name)?
            }
            ["paste"] => st.queue_paste(true)?,
            ["paste", "all"] => st.queue_paste(false)?,
            ["paste", "cancel"] => {
                st.paste_queue.clear();
                "collage annulé".into()
            }
            ["clear"] => {
                st.placements.clear();
                st.verifier = None;
                "tous les placements ont été retirés".into()
            }
            ["list"] => return Ok(st.describe()),
            _ => return Err("commande inconnue".into()),
        };
        Ok(vec![msg])
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn register_client_commands(
        &self,
        _: &mut dyn ClientHost,
        event: &mut RegisterClientCommandsEvent<'_>,
    ) {
        for usage in USAGES {
            event.commands.push(Command::new(usage));
        }
    }

    fn command(&self, host: &mut dyn ClientHost, event: &mut CommandEvent<'_>) -> Flow {
        let words: Vec<&str> = event.command.split_whitespace().collect();
        let Some((&"litematica", args)) = words.split_first() else {
            return Flow::Continue;
        };
        for line in self.run(&*host, args).unwrap_or_else(|e| vec![e]) {
            say(host, line);
        }
        Flow::Cancel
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

    /// Contours (placements, sélection, erreurs) et blocs fantômes.
    fn submit_custom_geometry(&self, _: &dyn ClientHost, event: &mut SubmitCustomGeometryEvent<'_>) {
        let Ok(mut state) = self.state.lock() else { return };
        let eye = event.view.camera;
        let mut segments = state.outline_segments();
        segments.extend(state.verifier_segments(eye));
        let lines: Vec<WorldLine> = segments
            .into_iter()
            .map(|(a, b, color)| WorldLine::new(a, b, color, 2.0, WorldDepth::Tested))
            .collect();
        if !lines.is_empty() {
            let _ = event.draw.lines(&lines);
        }
        if !state.config.render_ghost {
            return;
        }
        let usage = event.draw.usage();
        let free = usage.quad_capacity.saturating_sub(usage.quads) as usize;
        let quads: Vec<WorldQuad> = state
            .ghost_quads(eye, free)
            .into_iter()
            .map(|(corners, color)| WorldQuad::new(corners, color, WorldDepth::Tested))
            .collect();
        if !quads.is_empty() {
            let _ = event.draw.quads(&quads);
        }
    }
}
