//! Zones de sélection (`AreaSelection`, `SelectionBox`) et capture d'un schéma depuis le monde
//! (équivalent de `LitematicaSchematic.createFromWorld`).

use crate::litematic::{BlockState, Litematic, Metadata, Region};
use crate::position::{self, IntBox, Pos};
use crate::verifier::WorldView;

const AIR: &str = "minecraft:air";

#[derive(Debug, Clone, PartialEq)]
pub struct SelectionBox {
    pub name: String,
    pub pos1: Option<Pos>,
    pub pos2: Option<Pos>,
}

impl SelectionBox {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), pos1: None, pos2: None }
    }

    /// La boîte n'existe que si les deux coins sont posés.
    pub fn bounds(&self) -> Option<IntBox> {
        Some(IntBox::from_corners(self.pos1?, self.pos2?))
    }
}

/// `SelectionMode` : en mode simple une seule boîte, en mode expert autant que l'on veut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    Simple,
    Expert,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AreaSelection {
    pub name: String,
    pub mode: SelectionMode,
    boxes: Vec<SelectionBox>,
    selected: Option<usize>,
    explicit_origin: Option<Pos>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaptureReport {
    pub regions: usize,
    pub blocks: u64,
    /// Blocs dont le chunk n'est pas chargé : laissés vides dans le schéma.
    pub missing: u64,
}

impl AreaSelection {
    pub fn new(name: &str, mode: SelectionMode) -> Self {
        let mut s = Self { name: name.to_string(), mode, boxes: Vec::new(), selected: None, explicit_origin: None };
        if mode == SelectionMode::Simple {
            s.boxes.push(SelectionBox::new("Box 1"));
            s.selected = Some(0);
        }
        s
    }

    pub fn boxes(&self) -> &[SelectionBox] {
        &self.boxes
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    pub fn selected_box(&self) -> Option<&SelectionBox> {
        self.boxes.get(self.selected?)
    }

    /// Ajoute une boîte (refusé en mode simple) ; le nom est rendu unique par un suffixe.
    pub fn add_box(&mut self, name: &str) -> Option<usize> {
        if self.mode == SelectionMode::Simple {
            return None;
        }
        let unique = self.unique_name(name);
        self.boxes.push(SelectionBox::new(&unique));
        self.selected = Some(self.boxes.len() - 1);
        self.selected
    }

    fn unique_name(&self, base: &str) -> String {
        let taken = |n: &str| self.boxes.iter().any(|b| b.name == n);
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap()
    }

    pub fn remove_box(&mut self, index: usize) -> bool {
        if self.mode == SelectionMode::Simple || index >= self.boxes.len() {
            return false;
        }
        self.boxes.remove(index);
        self.selected = match self.selected {
            Some(s) if s == index => None,
            Some(s) if s > index => Some(s - 1),
            other => other,
        };
        true
    }

    pub fn select(&mut self, index: Option<usize>) -> bool {
        match index {
            Some(i) if i >= self.boxes.len() => false,
            _ => {
                self.selected = index;
                true
            }
        }
    }

    /// `corner` vaut 1 ou 2.
    pub fn set_corner(&mut self, index: usize, corner: u8, pos: Pos) -> bool {
        let Some(b) = self.boxes.get_mut(index) else { return false };
        match corner {
            1 => b.pos1 = Some(pos),
            2 => b.pos2 = Some(pos),
            _ => return false,
        }
        true
    }

    pub fn set_origin(&mut self, origin: Option<Pos>) {
        self.explicit_origin = origin;
    }

    /// Origine explicite, sinon le premier coin de la première boîte (`getEffectiveOrigin`).
    pub fn effective_origin(&self) -> Option<Pos> {
        self.explicit_origin.or_else(|| self.boxes.iter().find_map(|b| b.pos1))
    }

    pub fn all_bounds(&self) -> Vec<IntBox> {
        self.boxes.iter().filter_map(SelectionBox::bounds).collect()
    }

    pub fn enclosing_box(&self) -> Option<IntBox> {
        position::enclosing_box(self.all_bounds())
    }

    pub fn move_by(&mut self, delta: Pos) {
        for b in &mut self.boxes {
            b.pos1 = b.pos1.map(|p| position::add(p, delta));
            b.pos2 = b.pos2.map(|p| position::add(p, delta));
        }
        self.explicit_origin = self.explicit_origin.map(|p| position::add(p, delta));
    }

    /// Copie les boîtes complètes dans un schéma ; chaque boîte devient une région dont la position
    /// est relative à l'origine. Les tile entities et entités ne sont pas capturées : un client ne
    /// reçoit pas leurs données complètes.
    pub fn capture(&self, world: &dyn WorldView, name: &str, author: &str) -> Option<(Litematic, CaptureReport)> {
        let origin = self.effective_origin()?;
        let mut report = CaptureReport::default();
        let mut regions: Vec<Region> = Vec::new();
        for b in &self.boxes {
            let Some(bounds) = b.bounds() else { continue };
            let size = bounds.size();
            let vol = size[0] as usize * size[1] as usize * size[2] as usize;
            let mut region = Region {
                name: b.name.clone(),
                position: position::sub(bounds.min, origin),
                size,
                palette: vec![BlockState::new(AIR)],
                blocks: vec![0; vol],
                tile_entities: Vec::new(),
                entities: Vec::new(),
                pending_block_ticks: Vec::new(),
                pending_fluid_ticks: Vec::new(),
            };
            for p in bounds.positions() {
                let local = position::sub(p, bounds.min);
                match world.block_at(p) {
                    Some(state) => {
                        region.set_block(local[0] as usize, local[1] as usize, local[2] as usize, state);
                        report.blocks += 1;
                    }
                    None => report.missing += 1,
                }
            }
            regions.push(region);
        }
        if regions.is_empty() {
            return None;
        }
        report.regions = regions.len();
        let enclosing = self.enclosing_box()?;
        let metadata = Metadata {
            name: name.to_string(),
            author: author.to_string(),
            total_volume: regions.iter().map(|r| r.volume() as i64).sum(),
            total_blocks: regions.iter().map(Region::non_air_count).sum(),
            enclosing_size: enclosing.size(),
            ..Metadata::default()
        };
        Some((Litematic { data_version: 0, version: 6, metadata, regions }, report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::ChunkPos;
    use std::collections::HashMap;

    struct World(HashMap<Pos, BlockState>);
    impl WorldView for World {
        fn block_at(&self, pos: Pos) -> Option<BlockState> {
            self.0.get(&pos).cloned()
        }
        fn is_chunk_loaded(&self, _: ChunkPos) -> bool {
            true
        }
    }

    #[test]
    fn simple_mode_has_one_fixed_box() {
        let mut s = AreaSelection::new("s", SelectionMode::Simple);
        assert_eq!(s.boxes().len(), 1);
        assert!(s.add_box("x").is_none());
        assert!(!s.remove_box(0));
        assert!(s.set_corner(0, 1, [0, 0, 0]));
        assert!(!s.set_corner(0, 3, [0, 0, 0]));
        assert!(s.selected_box().unwrap().bounds().is_none());
    }

    #[test]
    fn expert_mode_names_and_selection() {
        let mut s = AreaSelection::new("s", SelectionMode::Expert);
        assert_eq!(s.add_box("Box"), Some(0));
        assert_eq!(s.add_box("Box"), Some(1));
        assert_eq!(s.boxes()[1].name, "Box 2");
        s.select(Some(0));
        assert!(s.remove_box(0));
        assert_eq!(s.selected_index(), None);
        assert_eq!(s.boxes()[0].name, "Box 2");
        assert!(!s.select(Some(5)));
    }

    #[test]
    fn origin_and_move() {
        let mut s = AreaSelection::new("s", SelectionMode::Expert);
        let i = s.add_box("a").unwrap();
        s.set_corner(i, 1, [10, 64, 10]);
        s.set_corner(i, 2, [12, 66, 11]);
        assert_eq!(s.effective_origin(), Some([10, 64, 10]));
        s.set_origin(Some([0, 0, 0]));
        s.move_by([1, 1, 1]);
        assert_eq!(s.effective_origin(), Some([1, 1, 1]));
        let b = s.enclosing_box().unwrap();
        assert_eq!((b.min, b.max), ([11, 65, 11], [13, 67, 12]));
    }

    #[test]
    fn capture_builds_regions_relative_to_origin() {
        let mut s = AreaSelection::new("s", SelectionMode::Expert);
        let i = s.add_box("a").unwrap();
        s.set_corner(i, 1, [10, 64, 10]);
        s.set_corner(i, 2, [11, 64, 10]);
        let j = s.add_box("b").unwrap();
        s.set_corner(j, 1, [20, 64, 10]);
        s.set_corner(j, 2, [20, 64, 10]);
        let k = s.add_box("incomplete").unwrap();
        s.set_corner(k, 1, [0, 0, 0]);
        let mut w = HashMap::new();
        w.insert([10, 64, 10], BlockState::new("minecraft:stone"));
        w.insert([11, 64, 10], BlockState::new(AIR));
        // [20,64,10] absent : chunk non chargé
        let (l, r) = s.capture(&World(w), "tour", "moi").unwrap();
        assert_eq!(r, CaptureReport { regions: 2, blocks: 2, missing: 1 });
        assert_eq!(l.regions[0].position, [0, 0, 0]);
        assert_eq!(l.regions[1].position, [10, 0, 0]);
        assert_eq!(l.regions[0].block(0, 0, 0).unwrap().name, "minecraft:stone");
        assert_eq!(l.regions[0].block(1, 0, 0).unwrap().name, AIR);
        assert_eq!(l.metadata.total_blocks, 1);
        assert_eq!(l.metadata.enclosing_size, [11, 1, 1]); // x 10..=20, la boîte incomplète est ignorée
        // aller-retour fichier
        let back = Litematic::from_bytes(&l.to_bytes().unwrap()).unwrap();
        assert_eq!(back.regions.len(), 2);
    }

    #[test]
    fn capture_needs_a_complete_box() {
        let s = AreaSelection::new("s", SelectionMode::Simple);
        assert!(s.capture(&World(HashMap::new()), "x", "y").is_none());
    }
}
