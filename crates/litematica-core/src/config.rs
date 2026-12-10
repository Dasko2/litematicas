//! Options persistantes du mod (sous-ensemble de `Configs.Generic` / `Configs.Visuals`),
//! stockées en `clé=valeur`, une par ligne ; les clés inconnues et les lignes invalides sont ignorées.

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// `renderBlocksAsTranslucent` / opacité du fantôme, entre 0 et 1.
    pub ghost_opacity: f32,
    pub render_ghost: bool,
    pub render_selection_boxes: bool,
    pub render_placement_boxes: bool,
    /// Nombre maximal de positions erronées dessinées par le vérificateur.
    pub max_verifier_overlay: usize,
    /// `IGNORE_EXISTING_FLUIDS`.
    pub ignore_existing_fluids: bool,
    /// `REQUIRE_ADJACENT_CHUNKS`.
    pub require_adjacent_chunks: bool,
    /// Commandes de collage envoyées par tick (trop haut : le serveur peut sanctionner le spam).
    pub paste_commands_per_tick: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ghost_opacity: 0.6,
            render_ghost: true,
            render_selection_boxes: true,
            render_placement_boxes: true,
            max_verifier_overlay: 1000,
            ignore_existing_fluids: false,
            require_adjacent_chunks: true,
            paste_commands_per_tick: 4,
        }
    }
}

fn parse_bool(v: &str) -> Option<bool> {
    match v {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "ghost_opacity" => {
                    if let Ok(f) = v.parse::<f32>() {
                        if f.is_finite() {
                            c.ghost_opacity = f.clamp(0.0, 1.0);
                        }
                    }
                }
                "render_ghost" => c.render_ghost = parse_bool(v).unwrap_or(c.render_ghost),
                "render_selection_boxes" => c.render_selection_boxes = parse_bool(v).unwrap_or(c.render_selection_boxes),
                "render_placement_boxes" => c.render_placement_boxes = parse_bool(v).unwrap_or(c.render_placement_boxes),
                "max_verifier_overlay" => {
                    if let Ok(n) = v.parse::<usize>() {
                        c.max_verifier_overlay = n.clamp(1, 100_000);
                    }
                }
                "ignore_existing_fluids" => c.ignore_existing_fluids = parse_bool(v).unwrap_or(c.ignore_existing_fluids),
                "require_adjacent_chunks" => c.require_adjacent_chunks = parse_bool(v).unwrap_or(c.require_adjacent_chunks),
                "paste_commands_per_tick" => {
                    if let Ok(n) = v.parse::<usize>() {
                        c.paste_commands_per_tick = n.clamp(1, 100);
                    }
                }
                _ => {}
            }
        }
        c
    }

    pub fn to_text(&self) -> String {
        format!(
            "ghost_opacity={}\nrender_ghost={}\nrender_selection_boxes={}\nrender_placement_boxes={}\nmax_verifier_overlay={}\nignore_existing_fluids={}\nrequire_adjacent_chunks={}\npaste_commands_per_tick={}\n",
            self.ghost_opacity,
            self.render_ghost,
            self.render_selection_boxes,
            self.render_placement_boxes,
            self.max_verifier_overlay,
            self.ignore_existing_fluids,
            self.require_adjacent_chunks,
            self.paste_commands_per_tick
        )
    }

    /// Couleur ARGB du fantôme d'après l'opacité (blanc, pour ne pas teinter les modèles).
    pub fn ghost_color(&self) -> u32 {
        let a = (self.ghost_opacity * 255.0).round() as u32;
        (a << 24) | 0x00FF_FFFF
    }

    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let mut c = Config::default();
        c.ghost_opacity = 0.25;
        c.render_ghost = false;
        c.max_verifier_overlay = 42;
        assert_eq!(Config::parse(&c.to_text()), c);
        assert_eq!(Config::parse(""), Config::default());
    }

    #[test]
    fn invalid_values_keep_defaults_and_clamp() {
        let c = Config::parse("ghost_opacity=9\nrender_ghost=maybe\nmax_verifier_overlay=0\nfoo=1\nnonsense\nghost_opacity=nan");
        assert_eq!(c.ghost_opacity, 1.0);
        assert!(c.render_ghost);
        assert_eq!(c.max_verifier_overlay, 1);
    }

    #[test]
    fn ghost_color_alpha() {
        let mut c = Config::default();
        c.ghost_opacity = 1.0;
        assert_eq!(c.ghost_color(), 0xFFFF_FFFF);
        c.ghost_opacity = 0.0;
        assert_eq!(c.ghost_color(), 0x00FF_FFFF);
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(Config::load(std::path::Path::new("/nonexistent/x.cfg")), Config::default());
    }
}
