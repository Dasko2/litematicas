//! État du mod : schémas chargés et leurs placements. Aucune dépendance au jeu, donc testable.
use std::path::Path;

use std::collections::{HashSet, VecDeque};

use litematica_core::config::Config;
use litematica_core::paste::plan_paste;
use litematica_core::selection::{AreaSelection, SelectionMode};
use litematica_core::formats::{SchematicFormat, read_any};
use litematica_core::ghost::{GhostBatch, build_batches};
use litematica_core::overlay::box_edges;
use litematica_core::placement::EnabledCondition;
use litematica_core::verifier::{SchematicVerifier, VerifierResultType, WorldView};
use litematica_core::{BlockState, Litematic, PlacedSchematic, SchematicPlacement};

/// `M` est ce qu'il faut pour dessiner un état (ici sa couleur RGB) ; générique pour tester sans le jeu.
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
    pub selection: AreaSelection,
    pub config: Config,
    config_loaded: bool,
    /// Commandes de collage en attente d'envoi.
    pub paste_queue: VecDeque<String>,
}

impl<M> Default for State<M> {
    fn default() -> Self {
        Self {
            placements: Vec::new(),
            dimension: None,
            verifier: None,
            selection: AreaSelection::new("Selection", SelectionMode::Simple),
            config: Config::default(),
            config_loaded: false,
            paste_queue: VecDeque::new(),
        }
    }
}

/// Fichier des options : `<config>/litematica/litematica.cfg`.
pub fn config_path(config_dir: &Path) -> std::path::PathBuf {
    config_dir.join("litematica").join("litematica.cfg")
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

/// Faces d'un cube unité (coins dans l'ordre du tour) et direction du voisin qui les masque.
const FACES: [([i32; 3], [[f64; 3]; 4]); 6] = [
    ([0, -1, 0], [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]]),
    ([0, 1, 0], [[0., 1., 0.], [0., 1., 1.], [1., 1., 1.], [1., 1., 0.]]),
    ([0, 0, -1], [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.], [1., 0., 0.]]),
    ([0, 0, 1], [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]]),
    ([-1, 0, 0], [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]]),
    ([1, 0, 0], [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]]),
];

impl State<u32> {
    /// Faces `(coins, ARGB)` des blocs fantômes, les plus proches de `eye` d'abord, au plus `max`.
    /// Les faces entre deux blocs fantômes sont omises ; l'opacité vient des options.
    pub fn ghost_quads(&self, eye: [f64; 3], max: usize) -> Vec<([[f64; 3]; 4], u32)> {
        let alpha = self.config.ghost_color() & 0xFF00_0000;
        let mut blocks: Vec<([i32; 3], u32)> = self
            .placements
            .iter()
            .flat_map(|l| &l.batches)
            .flat_map(|b| b.positions.iter().map(|p| (*p, b.model)))
            .collect();
        let filled: HashSet<[i32; 3]> = blocks.iter().map(|b| b.0).collect();
        let dist = |p: &[i32; 3]| (0..3).map(|i| (f64::from(p[i]) + 0.5 - eye[i]).powi(2)).sum::<f64>();
        blocks.sort_by(|a, b| dist(&a.0).total_cmp(&dist(&b.0)));
        blocks
            .into_iter()
            .flat_map(|(p, rgb)| {
                let filled = &filled;
                FACES
                    .iter()
                    .filter(move |(d, _)| !filled.contains(&[p[0] + d[0], p[1] + d[1], p[2] + d[2]]))
                    .map(move |(_, corners)| {
                        (corners.map(|c| std::array::from_fn(|i| f64::from(p[i]) + c[i])), alpha | rgb)
                    })
            })
            .take(max)
            .collect()
    }
}

impl<M> State<M> {
    /// Charge les options au premier appel (le dossier de configuration n'est connu que d'un hôte).
    pub fn ensure_config(&mut self, config_dir: &Path) {
        if !self.config_loaded {
            self.config = Config::load(&config_path(config_dir));
            self.config_loaded = true;
        }
    }

    /// Pose un coin de la boîte sélectionnée ; `corner` vaut 1 ou 2.
    pub fn set_selection_corner(&mut self, corner: u8, pos: [i32; 3]) -> Result<(), String> {
        let idx = self.selection.selected_index().ok_or("aucune boîte sélectionnée")?;
        if self.selection.set_corner(idx, corner, pos) {
            Ok(())
        } else {
            Err("coin invalide".into())
        }
    }

    /// Met en file le collage du premier placement par commandes ; renvoie un résumé.
    pub fn queue_paste(&mut self, skip_air: bool) -> Result<String, String> {
        let l = self.placements.first().ok_or("aucun placement chargé")?;
        let plan = plan_paste(&l.placed, skip_air);
        let n = plan.commands.len();
        let skipped = plan.skipped_unsafe;
        self.paste_queue.extend(plan.commands);
        Ok(format!(
            "{n} commandes en file pour {} blocs{}",
            plan.blocks,
            if skipped > 0 { format!(" ({skipped} blocs ignorés : noms suspects)") } else { String::new() }
        ))
    }

    /// Prochaines commandes à envoyer ce tick (au plus `paste_commands_per_tick`).
    pub fn take_paste_batch(&mut self) -> Vec<String> {
        let n = self.config.paste_commands_per_tick.min(self.paste_queue.len());
        self.paste_queue.drain(..n).collect()
    }

    /// Démarre un vérificateur sur le premier placement.
    pub fn start_verifier(&mut self) -> Result<(), String> {
        let l = self.placements.first().ok_or("aucun placement chargé")?;
        let mut v = SchematicVerifier::new(&l.placement.base.name);
        v.ignore_existing_fluids = self.config.ignore_existing_fluids;
        v.require_adjacent_chunks = self.config.require_adjacent_chunks;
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
        for pp in v.closest_selected_positions(r, self.config.max_verifier_overlay) {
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
        if self.config.render_selection_boxes {
            for b in self.selection.all_bounds() {
                out.extend(box_edges(&b, 0.002).into_iter().map(|(a, c)| (a, c, 0xFFFF_FF00)));
            }
        }
        if !self.config.render_placement_boxes {
            return out;
        }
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
    fn selection_corners_and_outline() {
        let mut s = State::<u8>::default();
        assert!(s.set_selection_corner(3, [0; 3]).is_err());
        s.set_selection_corner(1, [0, 0, 0]).unwrap();
        assert!(s.outline_segments().is_empty()); // un seul coin : pas de boîte
        s.set_selection_corner(2, [1, 1, 1]).unwrap();
        assert_eq!(s.outline_segments().len(), 12);
        s.config.render_selection_boxes = false;
        assert!(s.outline_segments().is_empty());
    }

    #[test]
    fn capture_to_file_rejects_bad_names_and_empty_selection() {
        let sel = AreaSelection::new("s", SelectionMode::Simple);
        struct W;
        impl WorldView for W {
            fn block_at(&self, _: [i32; 3]) -> Option<BlockState> {
                Some(BlockState::new("minecraft:stone"))
            }
            fn is_chunk_loaded(&self, _: litematica_core::position::ChunkPos) -> bool {
                true
            }
        }
        assert!(capture_to_file(&sel, &W, Path::new("/nonexistent"), "../x").is_err());
        assert!(capture_to_file(&sel, &W, Path::new("/nonexistent"), "ok").unwrap_err().contains("pos1"));
        let mut sel = sel;
        sel.set_corner(0, 1, [0; 3]);
        sel.set_corner(0, 2, [1, 0, 0]);
        let dir = std::env::temp_dir().join(format!("litematica-test-{}", std::process::id()));
        let msg = capture_to_file(&sel, &W, &dir, "tour").unwrap();
        assert!(msg.contains("2 blocs"));
        let back = Litematic::read_file(schematics_dir(&dir).join("tour.litematic")).unwrap();
        assert_eq!(back.regions[0].block(1, 0, 0).unwrap().name, "minecraft:stone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paste_queue_batches_by_config() {
        let mut s = State::<u8>::default();
        assert!(s.queue_paste(true).is_err());
        s.paste_queue.extend((0..10).map(|i| format!("/setblock {i} 0 0 minecraft:stone")));
        s.config.paste_commands_per_tick = 4;
        assert_eq!(s.take_paste_batch().len(), 4);
        assert_eq!(s.take_paste_batch().len(), 4);
        assert_eq!(s.take_paste_batch().len(), 2);
        assert!(s.take_paste_batch().is_empty());
    }

    #[test]
    fn verifier_needs_a_placement() {
        let mut s = State::<u8>::default();
        assert!(s.start_verifier().is_err());
        assert!(s.verifier_segments([0.0; 3]).is_empty());
    }

    #[test]
    fn ghost_quads_hide_inner_faces_and_respect_budget() {
        let mut s = State::<u32>::default();
        let schematic = {
            let mut sel = AreaSelection::new("s", SelectionMode::Simple);
            sel.set_corner(0, 1, [0; 3]);
            sel.set_corner(0, 2, [1, 0, 0]);
            struct W;
            impl WorldView for W {
                fn block_at(&self, _: [i32; 3]) -> Option<BlockState> {
                    Some(BlockState::new("minecraft:stone"))
                }
                fn is_chunk_loaded(&self, _: litematica_core::position::ChunkPos) -> bool {
                    true
                }
            }
            sel.capture(&W, "t", "").unwrap().0
        };
        let placement = SchematicPlacement::new(&schematic, [0; 3], "t");
        let placed = placement.build(&schematic);
        let mut loaded = Loaded { schematic, placement, placed, batches: Vec::new() };
        loaded.rebuild_batches(|_| Some(0x11_2233));
        s.placements.push(loaded);
        let quads = s.ghost_quads([0.0; 3], 100);
        assert_eq!(quads.len(), 10); // 2 × 6 faces, moins les 2 faces communes
        assert_eq!(quads[0].1 & 0x00FF_FFFF, 0x11_2233);
        assert_eq!(s.ghost_quads([0.0; 3], 3).len(), 3);
    }

    #[test]
    fn empty_state_draws_nothing() {
        assert!(State::<u8>::default().outline_segments().is_empty());
    }
}

/// Capture la sélection et l'enregistre en `.litematic` dans le dossier des schémas.
pub fn capture_to_file(
    selection: &AreaSelection,
    world: &dyn WorldView,
    config_dir: &Path,
    name: &str,
) -> Result<String, String> {
    if !valid_name(name) {
        return Err(format!("nom de schéma invalide : {name}"));
    }
    let (schem, report) = selection
        .capture(world, name, "")
        .ok_or("sélection vide : posez les deux coins avec /litematica pos1 et pos2")?;
    let dir = schematics_dir(config_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{name}.litematic"));
    schem.write_file(&path).map_err(|e| format!("écriture de {} : {e}", path.display()))?;
    let missing = if report.missing > 0 {
        format!(" ; {} blocs ignorés (chunks non chargés)", report.missing)
    } else {
        String::new()
    };
    Ok(format!("{name}.litematic enregistré ({} blocs{missing})", report.blocks))
}
