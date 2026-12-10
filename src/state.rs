//! État du mod : schémas chargés et leurs placements. Aucune dépendance au jeu, donc testable.
use std::path::Path;

use litematica_core::formats::{SchematicFormat, read_any};
use litematica_core::ghost::{GhostBatch, build_batches};
use litematica_core::overlay::box_edges;
use litematica_core::placement::EnabledCondition;
use litematica_core::verifier::{SchematicVerifier, VerifierResultType, WorldView};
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
    /// Dimension du niveau client courant (`client_level_load`), vide sans monde ouvert.
    pub dimension: Option<String>,
    /// Vérificateur du premier placement (pour l'instant un seul à la fois).
    pub verifier: Option<SchematicVerifier>,
}

impl<M> Default for State<M> {
    fn default() -> Self {
        Self { placements: Vec::new(), dimension: None, verifier: None }
    }
}

/// Couleurs ARGB des catégories d'erreur (`Configs.Colors`).
pub fn result_color(t: VerifierResultType) -> u32 {
    match t {
        VerifierResultType::Missing => 0xFF40_40FF,
        VerifierResultType::WrongBlock => 0xFFFF_2020,
        VerifierResultType::WrongState => 0xFFFF_A000,
        VerifierResultType::Extra => 0xFFFF_40FF,
        VerifierResultType::CorrectState => 0xFF20_FF20,
    }
}

/// Nombre maximal de positions erronées dessinées à la fois (`MAX_RENDERED_POSITIONS`-like).
pub const MAX_VERIFIER_OVERLAY: usize = 1000;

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
    // Sans extension, on essaie les formats pris en charge dans l'ordre.
    let candidates: Vec<String> = if SchematicFormat::from_extension(name).is_some() {
        vec![name.to_string()]
    } else {
        ["litematic", "schem", "nbt"].iter().map(|e| format!("{name}.{e}")).collect()
    };
    let dir = schematics_dir(config_dir);
    let file = candidates
        .iter()
        .find(|f| dir.join(f).is_file())
        .unwrap_or(&candidates[0])
        .clone();
    let path = dir.join(&file);
    let bytes = std::fs::read(&path).map_err(|e| format!("impossible de lire {} : {e}", path.display()))?;
    let schematic = read_any(&file, &bytes).map_err(|e| format!("{file} : {e}"))?;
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
    /// Démarre un vérificateur sur le premier placement.
    pub fn start_verifier(&mut self) -> Result<(), String> {
        let l = self.placements.first().ok_or("aucun placement chargé")?;
        let mut v = SchematicVerifier::new(&l.placement.base.name);
        v.start(&l.placed, None);
        for t in [VerifierResultType::Missing, VerifierResultType::WrongBlock, VerifierResultType::WrongState] {
            v.toggle_type_selected(t);
        }
        self.verifier = Some(v);
        Ok(())
    }

    /// Un pas de vérification : à appeler à chaque tick client. Renvoie le nombre de chunks traités.
    pub fn tick_verifier(&mut self, world: &dyn WorldView) -> usize {
        match (self.verifier.as_mut(), self.placements.first()) {
            (Some(v), Some(l)) => v.process(&l.placed, world),
            _ => 0,
        }
    }

    /// Contours des positions erronées les plus proches de `reference`.
    pub fn verifier_segments(&mut self, reference: [f64; 3]) -> Vec<([f64; 3], [f64; 3], u32)> {
        let Some(v) = self.verifier.as_mut() else { return Vec::new() };
        let r = [reference[0].floor() as i32, reference[1].floor() as i32, reference[2].floor() as i32];
        let mut out = Vec::new();
        for pp in v.closest_selected_positions(r, MAX_VERIFIER_OVERLAY) {
            let b = litematica_core::IntBox { min: pp.pos, max: pp.pos };
            let c = result_color(pp.pair.result);
            out.extend(box_edges(&b, 0.002).into_iter().map(|(a, e)| (a, e, c)));
        }
        out
    }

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
    fn verifier_needs_a_placement() {
        let mut s = State::<u8>::default();
        assert!(s.start_verifier().is_err());
        assert!(s.verifier_segments([0.0; 3]).is_empty());
    }

    #[test]
    fn empty_state_draws_nothing() {
        assert!(State::<u8>::default().outline_segments().is_empty());
    }
}
