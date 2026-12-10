//! État du mod : schémas chargés et leurs placements. Aucune dépendance au jeu, donc testable.
use std::path::Path;

use litematica_core::ghost::{GhostBatch, build_batches};
use litematica_core::overlay::box_edges;
use litematica_core::placement::EnabledCondition;
use litematica_core::{BlockState, Litematic, PlacedSchematic, SchematicPlacement};

/// `M` est le modèle dessinable (un `ModelRef` de Sunrise) ; générique pour tester sans le jeu.
pub struct Loaded<M> {
    pub schematic: Litematic,
    pub placement: SchematicPlacement,
    pub placed: PlacedSchematic,
    pub batches: Vec<GhostBatch<M>>,
}

impl<M: Copy> Loaded<M> {
    /// Recalcule les lots de rendu ; à refaire après un rechargement des ressources.
    pub fn rebuild_batches(&mut self, resolve: impl FnMut(&BlockState) -> Option<M>) {
        self.batches = build_batches(&self.placed, resolve);
    }
}

pub struct State<M> {
    pub placements: Vec<Loaded<M>>,
}

impl<M> Default for State<M> {
    fn default() -> Self {
        Self { placements: Vec::new() }
    }
}

/// Dossier des schémas : `<config>/litematica/schematics/`.
pub fn schematics_dir(config_dir: &Path) -> std::path::PathBuf {
    config_dir.join("litematica").join("schematics")
}

/// Noms de fichier acceptés : pas de séparateur de chemin ni de `..`.
fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
}

pub fn load_into<M: Copy>(
    state: &mut State<M>,
    resolve: impl FnMut(&BlockState) -> Option<M>,
    config_dir: &Path,
    name: &str,
    origin: [i32; 3],
) -> Result<String, String> {
    if !valid_name(name) {
        return Err(format!("nom de schéma invalide : {name}"));
    }
    let file = if name.ends_with(".litematic") { name.to_string() } else { format!("{name}.litematic") };
    let path = schematics_dir(config_dir).join(&file);
    let schematic = Litematic::read_file(&path)
        .map_err(|e| format!("impossible de lire {} : {e}", path.display()))?;
    let placement = SchematicPlacement::new(&schematic, origin, name);
    let regions = schematic.regions.len();
    let placed = placement.build(&schematic);
    let mut loaded = Loaded { schematic, placement, placed, batches: Vec::new() };
    loaded.rebuild_batches(resolve);
    let (blocks, drawn) = (loaded.placed.blocks.len(), loaded.batches.iter().map(|b| b.positions.len()).sum::<usize>());
    state.placements.push(loaded);
    Ok(format!(
        "{name} chargé en [{}, {}, {}] ({regions} région(s), {blocks} blocs, {drawn} affichables)",
        origin[0], origin[1], origin[2]
    ))
}

const COLOR_BOX: u32 = 0xFF00_FFFF;

impl<M> State<M> {
    pub fn describe(&self) -> Vec<String> {
        if self.placements.is_empty() {
            return vec!["aucun placement chargé".into()];
        }
        self.placements
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let b = l.placement.enclosing_box(&l.schematic);
                format!("#{i} {} : {:?} → {:?}", l.placement.base.name, b.min, b.max)
            })
            .collect()
    }

    /// Segments (départ, arrivée, couleur ARGB) de tous les contours de sous-régions.
    pub fn outline_segments(&self) -> Vec<([f64; 3], [f64; 3], u32)> {
        let mut out = Vec::new();
        for l in &self.placements {
            for (_, b) in l.placement.sub_region_boxes(&l.schematic, EnabledCondition::Enabled) {
                out.extend(box_edges(&b, 0.001).into_iter().map(|(a, c)| (a, c, COLOR_BOX)));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal() {
        let mut s = State::<u8>::default();
        for bad in ["../x", "a/b", "a\\b", "", ".."] {
            assert!(load_into(&mut s, |_| None, Path::new("/nonexistent"), bad, [0; 3]).is_err());
        }
    }

    #[test]
    fn missing_file_is_a_readable_error() {
        let mut s = State::<u8>::default();
        let e = load_into(&mut s, |_| None, Path::new("/nonexistent"), "foo", [0; 3]).unwrap_err();
        assert!(e.contains("foo.litematic"));
        assert!(s.placements.is_empty());
    }

    #[test]
    fn empty_state_draws_nothing() {
        assert!(State::<u8>::default().outline_segments().is_empty());
    }
}
