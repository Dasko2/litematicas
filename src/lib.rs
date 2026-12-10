//! Litematica pour Sunrise. Toute la logique indépendante du jeu est dans `litematica-core` ;
//! ce fichier ne fait que brancher les hooks.
mod state;

use std::sync::{Arc, Mutex};

use mod_api::{
    ClientHost, Command, CommandArgumentValue, Hooks, RegistrationContext, Text, WorldDepth,
    WorldDrawContext, WorldLine, WorldRenderView,
};

use state::{State, load_into};

#[derive(Default)]
struct Mod {
    state: Arc<Mutex<State>>,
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
                match load_into(&mut st.lock().ok()?, &dir, name, origin) {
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
    }
}
