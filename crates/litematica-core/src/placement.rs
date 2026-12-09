//! Placements de schémas : port de `litematica.schematic.placement`
//! (`BasePlacement`, `SubRegionPlacement`, `SchematicPlacement`).
//!
//! La géométrie suit le Java à l'identique :
//! - position d'un bloc : `T_sous-région(T_principal(local)) + T_principal(position de la région) + origine`,
//!   où `local` part du coin minimal de la région (`PositionUtils.getTransformedPlacementPosition`,
//!   `SchematicPlacingUtils.placeBlocksToWorld`) ;
//! - boîte d'une sous-région : coin 1 = `T_principal(position région) + origine`, coin 2 =
//!   `T_sous-région(T_principal(fin relative)) + coin 1` (`SchematicPlacement.getSelectionBoxForRegion`) ;
//! - état d'un bloc : miroir principal, miroir de la sous-région (axe échangé si la rotation
//!   principale vaut ±90°), puis rotation cumulée.

use crate::litematic::{BlockState, Litematic, Region};
use crate::position::{self, IntBox, Pos};
use crate::transform::{Mirror, Rotation, Transform};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

/// `EnabledCondition`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnabledCondition {
    Any,
    Enabled,
    Disabled,
}

/// Champs communs au placement principal et aux sous-régions (`BasePlacement`).
#[derive(Debug, Clone, PartialEq)]
pub struct BasePlacement {
    pub name: String,
    pub position: Pos,
    pub transform: Transform,
    pub enabled: bool,
    pub ignore_entities: bool,
    pub render_enclosing_box: bool,
    /// Bits `COORD_X`, `COORD_Y`, `COORD_Z` de `position`.
    pub coordinate_lock_mask: u8,
    /// Couleur ARGB de la boîte englobante.
    pub bounding_box_color: u32,
}

impl BasePlacement {
    pub fn new(name: &str, position: Pos) -> Self {
        Self {
            name: name.to_string(),
            position,
            transform: Transform::IDENTITY,
            enabled: true,
            ignore_entities: false,
            render_enclosing_box: false,
            coordinate_lock_mask: 0,
            bounding_box_color: 0xFFFF_FFFF,
        }
    }

    pub fn matches_requirement(&self, condition: EnabledCondition) -> bool {
        match condition {
            EnabledCondition::Any => true,
            EnabledCondition::Enabled => self.enabled,
            EnabledCondition::Disabled => !self.enabled,
        }
    }

    /// Déplace en respectant les coordonnées verrouillées. Renvoie `false` si une
    /// coordonnée verrouillée a empêché le déplacement demandé (message d'erreur du Java).
    pub fn set_position(&mut self, pos: Pos) -> bool {
        let new_pos = position::partially_locked_position(self.position, pos, self.coordinate_lock_mask);
        if new_pos != self.position {
            self.position = new_pos;
            true
        } else {
            !(pos != self.position && self.coordinate_lock_mask != 0)
        }
    }

    pub fn set_coordinate_locked(&mut self, bit: u8, locked: bool) {
        if locked {
            self.coordinate_lock_mask |= bit;
        } else {
            self.coordinate_lock_mask &= !bit;
        }
    }

    pub fn is_coordinate_locked(&self, bit: u8) -> bool {
        self.coordinate_lock_mask & bit != 0
    }
}

/// Placement d'une région du schéma (`SubRegionPlacement`).
#[derive(Debug, Clone, PartialEq)]
pub struct SubRegionPlacement {
    pub base: BasePlacement,
    pub default_pos: Pos,
    pub display_name: String,
}

impl SubRegionPlacement {
    pub fn new(pos: Pos, name: &str) -> Self {
        Self::with_default(pos, pos, name)
    }

    pub fn with_default(pos: Pos, default_pos: Pos, name: &str) -> Self {
        Self { base: BasePlacement::new(name, pos), default_pos, display_name: name.to_string() }
    }

    pub fn name(&self) -> &str {
        &self.base.name
    }

    pub fn is_modified_from_default(&self) -> bool {
        self.is_modified(self.default_pos)
    }

    pub fn is_modified(&self, default_position: Pos) -> bool {
        !self.base.enabled
            || self.base.ignore_entities
            || self.base.transform.mirror != Mirror::None
            || self.base.transform.rotation != Rotation::None
            || self.base.position != default_position
    }

    /// Faut-il l'enregistrer ? (`shouldSave`)
    pub fn should_save(&self) -> bool {
        self.is_modified_from_default() || self.display_name != self.base.name
    }

    pub fn reset_to_original_values(&mut self) {
        self.base.position = self.default_pos;
        self.base.transform = Transform::IDENTITY;
        self.base.enabled = true;
        self.base.ignore_entities = false;
    }
}

/// Résultat du placement d'un schéma : blocs en coordonnées du monde.
#[derive(Debug, Clone, Default)]
pub struct PlacedSchematic {
    pub palette: Vec<BlockState>,
    /// Blocs non vides, dans leur état final. L'air n'y figure pas : c'est le contenu des
    /// boîtes moins ces positions.
    pub blocks: HashMap<Pos, u32>,
    /// Positions de blocs `structure_void` (jamais posés, voir `placeBlocksToWorld`).
    pub structure_void: HashSet<Pos>,
    /// Boîte de chaque sous-région activée.
    pub boxes: Vec<(String, IntBox)>,
}

impl PlacedSchematic {
    pub fn block_at(&self, pos: Pos) -> Option<&BlockState> {
        self.blocks.get(&pos).map(|i| &self.palette[*i as usize])
    }

    /// Le placement prévoit-il de l'air (ou rien) à cette position à l'intérieur d'une boîte ?
    pub fn expects_air_at(&self, pos: Pos) -> bool {
        !self.blocks.contains_key(&pos)
            && !self.structure_void.contains(&pos)
            && self.boxes.iter().any(|(_, b)| b.contains(pos))
    }
}

/// Placement d'un schéma dans le monde (`SchematicPlacement`).
#[derive(Debug, Clone, PartialEq)]
pub struct SchematicPlacement {
    pub base: BasePlacement,
    pub schematic_file: Option<PathBuf>,
    /// Trié par nom pour un ordre stable (le Java utilise une `HashMap`).
    pub sub_regions: BTreeMap<String, SubRegionPlacement>,
    pub locked: bool,
    pub selected_sub_region: Option<String>,
}

impl SchematicPlacement {
    /// Crée un placement à `origin` avec une sous-région par région du schéma, à sa
    /// position d'origine (`resetAllSubRegionsToSchematicValues`).
    pub fn new(schematic: &Litematic, origin: Pos, name: &str) -> Self {
        let sub_regions = schematic
            .regions
            .iter()
            .map(|r| (r.name.clone(), SubRegionPlacement::new(r.position, &r.name)))
            .collect();
        Self {
            base: BasePlacement::new(name, origin),
            schematic_file: None,
            sub_regions,
            locked: false,
            selected_sub_region: None,
        }
    }

    pub fn origin(&self) -> Pos {
        self.base.position
    }

    pub fn transform(&self) -> Transform {
        self.base.transform
    }

    pub fn sub_region(&self, name: &str) -> Option<&SubRegionPlacement> {
        self.sub_regions.get(name)
    }

    pub fn enabled_sub_regions(&self) -> impl Iterator<Item = &SubRegionPlacement> {
        self.sub_regions.values().filter(|s| s.base.enabled)
    }

    pub fn is_region_placement_modified(&self, schematic: &Litematic) -> bool {
        if schematic.regions.len() != self.sub_regions.len() {
            return true;
        }
        schematic.regions.iter().any(|r| match self.sub_regions.get(&r.name) {
            Some(p) => p.is_modified(r.position),
            None => true,
        })
    }

    /// `getSelectionBoxForRegion` : boîte d'une région dans le monde.
    pub fn box_for_region(&self, sub: &SubRegionPlacement, region: &Region) -> IntBox {
        let main = self.base.transform;
        let origin_abs = position::add(main.apply_pos(sub.base.position), self.base.position);
        let end_rel = position::relative_end_from_size(region.size);
        let end = sub.base.transform.apply_pos(main.apply_pos(end_rel));
        IntBox::from_corners(origin_abs, position::add(end, origin_abs))
    }

    /// `getSubRegionBoxes` : boîtes des sous-régions qui correspondent à la condition.
    pub fn sub_region_boxes(
        &self,
        schematic: &Litematic,
        condition: EnabledCondition,
    ) -> Vec<(String, IntBox)> {
        schematic
            .regions
            .iter()
            .filter_map(|r| {
                let sub = self.sub_regions.get(&r.name)?;
                sub.base
                    .matches_requirement(condition)
                    .then(|| (r.name.clone(), self.box_for_region(sub, r)))
            })
            .collect()
    }

    /// `updateEnclosingBox` : boîte autour de toutes les sous-régions (activées ou non).
    /// Sans région, la boîte se réduit à l'origine du monde, comme dans le Java.
    pub fn enclosing_box(&self, schematic: &Litematic) -> IntBox {
        position::enclosing_box(
            self.sub_region_boxes(schematic, EnabledCondition::Any).into_iter().map(|(_, b)| b),
        )
        .unwrap_or(IntBox { min: [0; 3], max: [0; 3] })
    }

    /// `moveSubRegionTo` : déplace une sous-région vers une position **du monde**.
    pub fn move_sub_region_to(&mut self, name: &str, world_pos: Pos) -> bool {
        let rel = position::sub(world_pos, self.base.position);
        let rel = self.base.transform.reverse_pos(rel);
        match self.sub_regions.get_mut(name) {
            Some(sub) => sub.base.set_position(rel),
            None => false,
        }
    }

    /// Transformation d'état d'un bloc, dans l'ordre du Java (`placeBlocksToWorld`).
    pub fn transform_state(&self, state: &BlockState, sub: &SubRegionPlacement) -> BlockState {
        let main = self.base.transform;
        let mirror_main = main.mirror;
        let mut mirror_sub = sub.base.transform.mirror;
        if mirror_sub != Mirror::None && matches!(main.rotation, Rotation::Cw90 | Rotation::Ccw90) {
            mirror_sub = if mirror_sub == Mirror::LeftRight { Mirror::FrontBack } else { Mirror::LeftRight };
        }
        let rotation = main.rotation.add(sub.base.transform.rotation);

        let s = Transform::new(Rotation::None, mirror_main).apply_state(state);
        let s = Transform::new(Rotation::None, mirror_sub).apply_state(&s);
        Transform::new(rotation, Mirror::None).apply_state(&s)
    }

    /// Place le schéma : tous les blocs des sous-régions activées, en coordonnées du monde.
    /// Une région placée plus tard remplace une région précédente aux mêmes positions.
    pub fn build(&self, schematic: &Litematic) -> PlacedSchematic {
        let main = self.base.transform;
        let mut out = PlacedSchematic::default();
        let mut interned: HashMap<BlockState, u32> = HashMap::new();

        for region in &schematic.regions {
            let Some(sub) = self.sub_regions.get(&region.name) else { continue };
            if !sub.base.enabled {
                continue;
            }
            out.boxes.push((region.name.clone(), self.box_for_region(sub, region)));

            // Décalage du coin minimal de la région par rapport à sa position (posMinRel - regionPos).
            let end_rel = position::relative_end_from_size(region.size);
            let lower = [end_rel[0].min(0), end_rel[1].min(0), end_rel[2].min(0)];
            let region_pos_abs = position::add(main.apply_pos(sub.base.position), self.base.position);

            // États transformés, une fois par entrée de palette.
            let ids: Vec<Option<u32>> = region
                .palette
                .iter()
                .map(|s| {
                    if s.is_air() || s.name == "minecraft:structure_void" {
                        return None;
                    }
                    let t = self.transform_state(s, sub);
                    let id = *interned.entry(t.clone()).or_insert_with(|| {
                        out.palette.push(t);
                        (out.palette.len() - 1) as u32
                    });
                    Some(id)
                })
                .collect();

            let [sx, sy, sz] = region.abs_size();
            for y in 0..sy {
                for z in 0..sz {
                    for x in 0..sx {
                        let idx = (y * sz + z) * sx + x;
                        let pal = region.blocks[idx] as usize;
                        let local = [lower[0] + x as i32, lower[1] + y as i32, lower[2] + z as i32];
                        let p = position::add(
                            sub.base.transform.apply_pos(main.apply_pos(local)),
                            region_pos_abs,
                        );
                        match ids[pal] {
                            Some(id) => {
                                out.structure_void.remove(&p);
                                out.blocks.insert(p, id);
                            }
                            None if region.palette[pal].name == "minecraft:structure_void" => {
                                out.blocks.remove(&p);
                                out.structure_void.insert(p);
                            }
                            None => {
                                // Air : écrase un bloc posé par une région précédente.
                                out.blocks.remove(&p);
                                out.structure_void.remove(&p);
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::litematic::Metadata;
    use crate::position::{COORD_X, COORD_Y};

    fn st(name: &str, facing: Option<&str>) -> BlockState {
        let mut s = BlockState::new(name);
        if let Some(f) = facing {
            s.properties.push(("facing".into(), f.into()));
        }
        s
    }

    fn region(name: &str, pos: Pos, size: Pos) -> Region {
        let vol = (size[0].abs() * size[1].abs() * size[2].abs()) as usize;
        Region {
            name: name.into(),
            position: pos,
            size,
            palette: vec![st("minecraft:air", None)],
            blocks: vec![0; vol],
            tile_entities: vec![],
            entities: vec![],
            pending_block_ticks: vec![],
            pending_fluid_ticks: vec![],
        }
    }

    fn lit(regions: Vec<Region>) -> Litematic {
        Litematic {
            data_version: 0,
            version: 6,
            metadata: Metadata {
                name: "t".into(),
                author: String::new(),
                description: String::new(),
                time_created: 0,
                time_modified: 0,
                total_volume: 0,
                total_blocks: 0,
                enclosing_size: [0; 3],
            },
            regions,
        }
    }

    #[test]
    fn identity_placement_uses_region_position_plus_origin() {
        let mut r = region("a", [1, 2, 3], [2, 1, 2]);
        r.set_block(1, 0, 1, st("minecraft:stone", None));
        let l = lit(vec![r]);
        let p = SchematicPlacement::new(&l, [100, 0, 0], "p");
        let placed = p.build(&l);
        assert_eq!(placed.block_at([102, 2, 4]).unwrap().name, "minecraft:stone");
        assert_eq!(placed.blocks.len(), 1);
        assert_eq!(placed.boxes[0].1, IntBox { min: [101, 2, 3], max: [102, 2, 4] });
    }

    #[test]
    fn negative_size_extends_backwards_from_the_region_position() {
        // Taille -3 en x : la région couvre x = pos-2 ..= pos.
        let mut r = region("a", [10, 0, 0], [-3, 1, 1]);
        r.set_block(0, 0, 0, st("minecraft:stone", None));
        let l = lit(vec![r]);
        let placed = SchematicPlacement::new(&l, [0; 3], "p").build(&l);
        assert!(placed.block_at([8, 0, 0]).is_some());
        assert_eq!(placed.boxes[0].1, IntBox { min: [8, 0, 0], max: [10, 0, 0] });
    }

    #[test]
    fn rotation_moves_the_box_like_the_java_code() {
        let l = lit(vec![region("a", [0, 0, 0], [3, 2, 4])]);
        let mut p = SchematicPlacement::new(&l, [10, 0, 0], "p");
        p.base.transform = Transform::new(Rotation::Cw90, Mirror::None);
        // fin relative (2,1,3) → cw90 → (-3,1,2) ; coin 1 = origine
        assert_eq!(p.sub_region_boxes(&l, EnabledCondition::Any)[0].1, IntBox { min: [7, 0, 0], max: [10, 1, 2] });
        assert_eq!(p.enclosing_box(&l), IntBox { min: [7, 0, 0], max: [10, 1, 2] });
    }

    /// Un bloc `facing=nord` et son voisin du nord : après n'importe quelle combinaison de
    /// transformations (placement + sous-région), le voisin doit rester du côté vers lequel
    /// l'état regarde. Vérifie que positions et états suivent la même géométrie que le Java.
    #[test]
    fn positions_and_states_stay_consistent_under_all_transforms() {
        let rots = [Rotation::None, Rotation::Cw90, Rotation::Cw180, Rotation::Ccw90];
        let mirrors = [Mirror::None, Mirror::LeftRight, Mirror::FrontBack];
        for &mr in &rots {
            for &mm in &mirrors {
                for &sr in &rots {
                    for &sm in &mirrors {
                        let mut r = region("a", [2, 0, 5], [1, 1, 2]);
                        // z=0 : voisin du nord ; z=1 : bloc regardant vers le nord
                        r.set_block(0, 0, 0, st("minecraft:stone", None));
                        r.set_block(0, 0, 1, st("minecraft:furnace", Some("north")));
                        let l = lit(vec![r]);
                        let mut p = SchematicPlacement::new(&l, [7, 3, -4], "p");
                        p.base.transform = Transform::new(mr, mm);
                        p.sub_regions.get_mut("a").unwrap().base.transform = Transform::new(sr, sm);
                        let placed = p.build(&l);

                        let (furnace_pos, furnace) = placed
                            .blocks
                            .iter()
                            .map(|(p, i)| (*p, &placed.palette[*i as usize]))
                            .find(|(_, s)| s.name == "minecraft:furnace")
                            .unwrap();
                        let (stone_pos, _) = placed
                            .blocks
                            .iter()
                            .map(|(p, i)| (*p, &placed.palette[*i as usize]))
                            .find(|(_, s)| s.name == "minecraft:stone")
                            .unwrap();
                        let delta = position::sub(stone_pos, furnace_pos);
                        let expected = match furnace.property("facing").unwrap() {
                            "north" => [0, 0, -1],
                            "south" => [0, 0, 1],
                            "east" => [1, 0, 0],
                            "west" => [-1, 0, 0],
                            other => panic!("facing inattendu {other}"),
                        };
                        assert_eq!(delta, expected, "main {mr:?}/{mm:?}, sous-région {sr:?}/{sm:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn disabled_sub_region_is_not_built_but_counts_for_enclosing_box() {
        let mut a = region("a", [0, 0, 0], [1, 1, 1]);
        a.set_block(0, 0, 0, st("minecraft:stone", None));
        let mut b = region("b", [5, 0, 0], [1, 1, 1]);
        b.set_block(0, 0, 0, st("minecraft:dirt", None));
        let l = lit(vec![a, b]);
        let mut p = SchematicPlacement::new(&l, [0; 3], "p");
        p.sub_regions.get_mut("b").unwrap().base.enabled = false;
        let placed = p.build(&l);
        assert_eq!(placed.blocks.len(), 1);
        assert_eq!(p.enclosing_box(&l), IntBox { min: [0, 0, 0], max: [5, 0, 0] });
        assert!(p.is_region_placement_modified(&l));
    }

    #[test]
    fn air_clears_blocks_of_earlier_regions_and_structure_void_is_skipped() {
        let mut a = region("a", [0, 0, 0], [2, 1, 1]);
        a.set_block(0, 0, 0, st("minecraft:stone", None));
        a.set_block(1, 0, 0, st("minecraft:stone", None));
        let mut b = region("b", [0, 0, 0], [2, 1, 1]);
        b.set_block(1, 0, 0, st("minecraft:structure_void", None));
        let l = lit(vec![a, b]);
        let placed = SchematicPlacement::new(&l, [0; 3], "p").build(&l);
        // b écrase la position 0 par de l'air et marque la 1 en structure_void
        assert!(placed.blocks.is_empty());
        assert!(placed.structure_void.contains(&[1, 0, 0]));
        assert!(placed.expects_air_at([0, 0, 0]));
        assert!(!placed.expects_air_at([1, 0, 0]));
    }

    #[test]
    fn reverse_transform_undoes_the_transform() {
        let rots = [Rotation::None, Rotation::Cw90, Rotation::Cw180, Rotation::Ccw90];
        let mirrors = [Mirror::None, Mirror::LeftRight, Mirror::FrontBack];
        for &r in &rots {
            for &m in &mirrors {
                let t = Transform::new(r, m);
                assert_eq!(t.reverse_pos(t.apply_pos([3, 4, -5])), [3, 4, -5], "{r:?} {m:?}");
            }
        }
    }

    #[test]
    fn move_sub_region_to_uses_the_world_position() {
        let l = lit(vec![region("a", [0, 0, 0], [1, 1, 1])]);
        let mut p = SchematicPlacement::new(&l, [10, 0, 0], "p");
        p.base.transform = Transform::new(Rotation::Cw90, Mirror::None);
        assert!(p.move_sub_region_to("a", [10, 0, 3]));
        // monde (10,0,3) → relatif (0,0,3) → inverse cw90 → (3,0,0)
        let rel = p.sub_region("a").unwrap().base.position;
        assert_eq!(rel, [3, 0, 0]);
        assert_eq!(p.base.transform.apply_pos(rel), [0, 0, 3]);
    }

    #[test]
    fn locked_coordinates_block_moves() {
        let mut b = BasePlacement::new("x", [1, 2, 3]);
        b.set_coordinate_locked(COORD_Y, true);
        assert!(b.set_position([5, 9, 5]));
        assert_eq!(b.position, [5, 2, 5]);
        b.set_coordinate_locked(COORD_X, true);
        assert!(!b.set_position([8, 2, 5]));
        assert_eq!(b.position, [5, 2, 5]);
    }

    #[test]
    fn sub_region_modified_flags() {
        let mut s = SubRegionPlacement::new([1, 2, 3], "a");
        assert!(!s.is_modified_from_default());
        assert!(!s.should_save());
        s.base.position = [2, 2, 3];
        assert!(s.is_modified_from_default());
        s.reset_to_original_values();
        assert_eq!(s.base.position, [1, 2, 3]);
        s.display_name = "autre".into();
        assert!(s.should_save());
    }
}
