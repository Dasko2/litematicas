//! Vérificateur de schéma : port de `litematica.schematic.verifier` et de
//! `litematica.task.SchematicVerifierTask`.
//!
//! Le Java compare, chunk par chunk, le « monde de schéma » au monde du client. Ici, l'attendu
//! vient d'un `PlacedSchematic` et le monde réel d'un `WorldView`. Les positions que le placement
//! ne remplit pas valent de l'air, `structure_void` compris (le monde de schéma du Java ne reçoit
//! jamais ce bloc). Comme dans le Java, deux sous-régions qui se recouvrent sont contrôlées
//! chacune : la position commune est comptée deux fois.

use crate::litematic::BlockState;
use crate::placement::PlacedSchematic;
use crate::position::{per_chunk_boxes, ChunkPos, IntBox, LayerRange, Pos};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Lecture du monde réel. `None` = position non chargée.
pub trait WorldView {
    fn block_at(&self, pos: Pos) -> Option<BlockState>;

    /// Le chunk est-il chargé côté client ? (`WorldWrap.isClientChunkLoaded`)
    fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VerifierResultType {
    CorrectState,
    Extra,
    Missing,
    WrongBlock,
    WrongState,
}

impl VerifierResultType {
    /// `INCORRECT_TYPES`, dans l'ordre du Java.
    pub const INCORRECT_TYPES: [VerifierResultType; 4] = [
        VerifierResultType::WrongBlock,
        VerifierResultType::WrongState,
        VerifierResultType::Missing,
        VerifierResultType::Extra,
    ];

    /// `SELECTABLE_CATEGORIES`.
    pub const SELECTABLE_CATEGORIES: [VerifierResultType; 5] = [
        VerifierResultType::WrongBlock,
        VerifierResultType::WrongState,
        VerifierResultType::Missing,
        VerifierResultType::Extra,
        VerifierResultType::CorrectState,
    ];

    /// Clé de traduction du Java (`litematica.name.schematic_verifier.*`).
    pub fn translation_key(self) -> &'static str {
        match self {
            VerifierResultType::CorrectState => "litematica.name.schematic_verifier.correct_state",
            VerifierResultType::Extra => "litematica.name.schematic_verifier.extra",
            VerifierResultType::Missing => "litematica.name.schematic_verifier.missing",
            VerifierResultType::WrongBlock => "litematica.name.schematic_verifier.wrong_blocks",
            VerifierResultType::WrongState => "litematica.name.schematic_verifier.wrong_state",
        }
    }

    /// `VerifierResultType.from`. Tous les types d'air comptent comme de l'air (le Java ne
    /// connaissait que `Blocks.AIR`). Avec `ignore_existing_fluids`, un liquide trouvé là où
    /// le schéma attend de l'air n'est pas « en trop » (`IGNORE_EXISTING_FLUIDS`).
    pub fn from(expected: &BlockState, found: &BlockState, ignore_existing_fluids: bool) -> Self {
        let both_air = expected.is_air() && found.is_air();
        if both_air || expected.same_state(found) {
            return VerifierResultType::CorrectState;
        }
        if !expected.is_air() {
            if found.is_air() {
                VerifierResultType::Missing
            } else if expected.name != found.name {
                VerifierResultType::WrongBlock
            } else {
                VerifierResultType::WrongState
            }
        } else if !ignore_existing_fluids || !is_liquid(found) {
            VerifierResultType::Extra
        } else {
            VerifierResultType::CorrectState
        }
    }
}

/// `Material.isLiquid` : eau, lave et colonnes de bulles.
fn is_liquid(s: &BlockState) -> bool {
    matches!(s.name.as_str(), "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column")
}

/// `BlockStatePair` : résultat + état attendu + état trouvé.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockStatePair {
    pub result: VerifierResultType,
    pub expected: BlockState,
    pub found: BlockState,
}

impl BlockStatePair {
    pub fn new(result: VerifierResultType, expected: BlockState, found: BlockState) -> Self {
        Self { result, expected: expected.normalized(), found: found.normalized() }
    }
}

/// `BlockStatePairCount`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockStatePairCount {
    pub pair: BlockStatePair,
    pub count: u64,
}

/// `BlockPairTypePosition`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairPosition {
    pub pair: BlockStatePair,
    pub pos: Pos,
}

/// `RunStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Stopped,
    Running,
    Paused,
    Finished,
}

/// `BlockInfoListType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockInfoListType {
    All,
    RenderLayers,
}

/// `VerifierStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifierStatus {
    pub status: RunStatus,
    pub processed_chunks: usize,
    pub total_chunks: usize,
    pub total_blocks: u64,
    pub correct_blocks: u64,
}

/// Rayon de chunks voisins à exiger avant de contrôler un chunk (`REQUIRE_ADJACENT_CHUNKS`).
fn are_surrounding_chunks_loaded(pos: ChunkPos, world: &dyn WorldView, radius: i32) -> bool {
    (pos.x - radius..=pos.x + radius)
        .all(|cx| (pos.z - radius..=pos.z + radius).all(|cz| world.is_chunk_loaded(ChunkPos::new(cx, cz))))
}

#[derive(Debug, Clone)]
pub struct SchematicVerifier {
    pub name: String,
    pub verifier_type: BlockInfoListType,
    pub ignore_existing_fluids: bool,
    pub require_adjacent_chunks: bool,
    auto_refresh: bool,
    status: RunStatus,

    boxes_in_chunks: BTreeMap<ChunkPos, Vec<IntBox>>,
    required_chunks: BTreeSet<ChunkPos>,
    completed_chunks: HashSet<ChunkPos>,

    results_per_chunk: HashMap<ChunkPos, HashMap<BlockStatePair, Vec<Pos>>>,
    counts_per_pair: HashMap<BlockStatePair, u64>,
    counts_per_type: HashMap<VerifierResultType, u64>,

    selected_types: HashSet<VerifierResultType>,
    selected_pairs: HashSet<BlockStatePair>,
    calculated_selected_pairs: HashSet<BlockStatePair>,
    ignored_pairs: HashSet<BlockStatePair>,
    visible_categories: HashSet<VerifierResultType>,

    all_selected_positions: Vec<PairPosition>,
    closest_selected_positions: Vec<PairPosition>,
    last_sort_position: Option<Pos>,
    counts_dirty: bool,
    selected_closest_dirty: bool,
    selected_pairs_dirty: bool,
    selected_positions_dirty: bool,
}

impl SchematicVerifier {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            verifier_type: BlockInfoListType::All,
            ignore_existing_fluids: false,
            require_adjacent_chunks: false,
            auto_refresh: false,
            status: RunStatus::Stopped,
            boxes_in_chunks: BTreeMap::new(),
            required_chunks: BTreeSet::new(),
            completed_chunks: HashSet::new(),
            results_per_chunk: HashMap::new(),
            counts_per_pair: HashMap::new(),
            counts_per_type: HashMap::new(),
            selected_types: HashSet::new(),
            selected_pairs: HashSet::new(),
            calculated_selected_pairs: HashSet::new(),
            ignored_pairs: HashSet::new(),
            visible_categories: VerifierResultType::INCORRECT_TYPES.into_iter().collect(),
            all_selected_positions: Vec::new(),
            closest_selected_positions: Vec::new(),
            last_sort_position: None,
            counts_dirty: false,
            selected_closest_dirty: false,
            selected_pairs_dirty: false,
            selected_positions_dirty: false,
        }
    }

    pub fn status(&self) -> RunStatus {
        self.status
    }
    pub fn auto_refresh(&self) -> bool {
        self.auto_refresh
    }
    pub fn toggle_auto_refresh(&mut self) {
        self.auto_refresh = !self.auto_refresh;
    }
    pub fn has_data(&self) -> bool {
        !self.results_per_chunk.is_empty()
    }
    pub fn touched_chunks(&self) -> impl Iterator<Item = &ChunkPos> {
        self.boxes_in_chunks.keys()
    }
    pub fn has_ignored_pairs(&self) -> bool {
        !self.ignored_pairs.is_empty()
    }

    // ---- catégories visibles

    pub fn is_category_visible(&self, t: VerifierResultType) -> bool {
        self.visible_categories.contains(&t)
    }
    pub fn toggle_category_visible(&mut self, t: VerifierResultType) {
        if !self.visible_categories.remove(&t) {
            self.visible_categories.insert(t);
        }
    }
    pub fn visible_categories_count(&self) -> usize {
        self.visible_categories.len()
    }

    // ---- cycle de vie (`start`, `pause`, `stop`, `reset`)

    /// Lance le contrôle. Un second appel pendant l'exécution met en pause ; reprendre après une
    /// pause garde les résultats acquis ; sinon tout repart de zéro sur les boîtes du placement.
    pub fn start(&mut self, placed: &PlacedSchematic, layer: Option<LayerRange>) {
        match self.status {
            RunStatus::Running => self.pause(),
            RunStatus::Paused => self.status = RunStatus::Running,
            _ => {
                self.clear();
                self.update_required_boxes(placed, layer);
                self.status = RunStatus::Running;
            }
        }
    }

    pub fn pause(&mut self) {
        if self.status == RunStatus::Running {
            self.status = RunStatus::Paused;
        }
    }

    pub fn stop(&mut self) {
        if self.status != RunStatus::Stopped {
            self.status = RunStatus::Stopped;
        }
    }

    pub fn reset(&mut self) {
        self.clear();
    }

    fn clear(&mut self) {
        self.boxes_in_chunks.clear();
        self.required_chunks.clear();
        self.completed_chunks.clear();
        self.results_per_chunk.clear();
        self.counts_per_pair.clear();
        self.counts_per_type.clear();
        self.selected_types.clear();
        self.selected_pairs.clear();
        self.calculated_selected_pairs.clear();
        self.ignored_pairs.clear();
        self.all_selected_positions.clear();
        self.closest_selected_positions.clear();
        self.status = RunStatus::Stopped;
    }

    /// `updateRequiredBoxes` : boîtes des sous-régions activées, découpées par chunk.
    fn update_required_boxes(&mut self, placed: &PlacedSchematic, layer: Option<LayerRange>) {
        self.boxes_in_chunks.clear();
        let boxes: Vec<IntBox> = placed.boxes.iter().map(|(_, b)| *b).collect();
        let range = if self.verifier_type == BlockInfoListType::RenderLayers { layer } else { None };
        for (chunk, b) in per_chunk_boxes(&boxes, range) {
            self.boxes_in_chunks.entry(chunk).or_default().push(b);
        }
        self.required_chunks = self.boxes_in_chunks.keys().copied().collect();
    }

    // ---- exécution (`SchematicVerifierTask`)

    fn can_process_chunk(&self, chunk: ChunkPos, world: &dyn WorldView) -> bool {
        let radius = if self.require_adjacent_chunks { 1 } else { 0 };
        are_surrounding_chunks_loaded(chunk, world, radius)
    }

    /// Contrôle tous les chunks requis qui sont prêts (un appel = un passage de la tâche).
    /// Renvoie le nombre de chunks traités. Passe à `Finished` quand plus rien n'est à faire.
    pub fn process(&mut self, placed: &PlacedSchematic, world: &dyn WorldView) -> usize {
        if matches!(self.status, RunStatus::Stopped | RunStatus::Paused) {
            return 0;
        }
        let ready: Vec<ChunkPos> = self
            .required_chunks
            .iter()
            .copied()
            .filter(|c| self.can_process_chunk(*c, world))
            .collect();
        for chunk in &ready {
            self.check_chunk(*chunk, placed, world);
            self.required_chunks.remove(chunk);
        }
        if self.required_chunks.is_empty() && self.status == RunStatus::Running {
            self.status = RunStatus::Finished;
        }
        ready.len()
    }

    /// `checkBlocksInChunk`.
    fn check_chunk(&mut self, chunk: ChunkPos, placed: &PlacedSchematic, world: &dyn WorldView) {
        let air = BlockState::new("minecraft:air");
        let mut results: HashMap<BlockStatePair, Vec<Pos>> = HashMap::new();
        for bb in self.boxes_in_chunks.get(&chunk).cloned().unwrap_or_default() {
            for pos in bb.positions() {
                let Some(found) = world.block_at(pos) else { continue };
                let expected = placed.block_at(pos).unwrap_or(&air);
                let result = VerifierResultType::from(expected, &found, self.ignore_existing_fluids);
                let pair = BlockStatePair::new(result, expected.clone(), found);
                results.entry(pair).or_default().push(pos);
            }
        }
        self.add_block_results_from_world(chunk, results);
    }

    /// `addBlockResultsFromWorld` : remplace les résultats du chunk.
    pub fn add_block_results_from_world(&mut self, chunk: ChunkPos, results: HashMap<BlockStatePair, Vec<Pos>>) {
        self.results_per_chunk.insert(chunk, results);
        self.completed_chunks.insert(chunk);
        self.counts_dirty = true;
        self.selected_pairs_dirty = true;
        self.selected_positions_dirty = true;
    }

    /// `reCheckChunks` : après un changement dans le monde, recontrôle les chunks déjà faits
    /// (si le rafraîchissement automatique est actif et que le contrôle n'est pas arrêté).
    pub fn re_check_chunks(&mut self, changed: &HashSet<ChunkPos>) {
        if self.auto_refresh && self.status != RunStatus::Stopped {
            for c in changed {
                if self.completed_chunks.contains(c) {
                    self.required_chunks.insert(*c);
                }
            }
        }
    }

    // ---- comptes et état

    fn update_counts_if_dirty(&mut self) {
        if !self.counts_dirty {
            return;
        }
        self.counts_per_pair.clear();
        self.counts_per_type.clear();
        for map in self.results_per_chunk.values() {
            for (pair, list) in map {
                *self.counts_per_pair.entry(pair.clone()).or_insert(0) += list.len() as u64;
                *self.counts_per_type.entry(pair.result).or_insert(0) += list.len() as u64;
            }
        }
        self.counts_dirty = false;
    }

    pub fn total_position_count_for(&mut self, t: VerifierResultType) -> u64 {
        self.update_counts_if_dirty();
        self.counts_per_type.get(&t).copied().unwrap_or(0)
    }

    /// `getCurrentStatus` : seuls les blocs attendus non vides comptent dans le total.
    pub fn current_status(&mut self) -> VerifierStatus {
        self.update_counts_if_dirty();
        let (mut total, mut correct) = (0u64, 0u64);
        for (pair, count) in &self.counts_per_pair {
            if !pair.expected.is_air() {
                total += count;
                if pair.result == VerifierResultType::CorrectState {
                    correct += count;
                }
            }
        }
        VerifierStatus {
            status: self.status,
            processed_chunks: self.completed_chunks.len(),
            total_chunks: self.boxes_in_chunks.len(),
            total_blocks: total,
            correct_blocks: correct,
        }
    }

    /// `getNonIgnoredBlockPairs`, triées pour un résultat stable.
    pub fn non_ignored_block_pairs(&mut self) -> Vec<BlockStatePairCount> {
        self.update_counts_if_dirty();
        let mut v: Vec<_> = self
            .counts_per_pair
            .iter()
            .filter(|(p, _)| !self.ignored_pairs.contains(*p))
            .map(|(p, c)| BlockStatePairCount { pair: p.clone(), count: *c })
            .collect();
        v.sort_by(|a, b| {
            (a.pair.result, &a.pair.expected.name, &a.pair.found.name)
                .cmp(&(b.pair.result, &b.pair.expected.name, &b.pair.found.name))
        });
        v
    }

    // ---- sélection et paires ignorées

    pub fn reset_ignored(&mut self) {
        self.ignored_pairs.clear();
    }

    pub fn clear_selection(&mut self) {
        self.selected_pairs.clear();
        self.selected_types.clear();
        self.calculated_selected_pairs.clear();
        self.selected_positions_dirty = true;
    }

    pub fn ignore_state_pair(&mut self, pair: BlockStatePair) {
        if self.calculated_selected_pairs.contains(&pair) {
            self.selected_pairs_dirty = true;
        }
        self.ignored_pairs.insert(pair);
    }

    pub fn toggle_type_selected(&mut self, t: VerifierResultType) {
        if !self.selected_types.remove(&t) {
            self.selected_types.insert(t);
        }
        self.selected_pairs_dirty = true;
    }

    pub fn toggle_pair_selected(&mut self, pair: BlockStatePair) {
        if !self.selected_pairs.remove(&pair) {
            self.selected_pairs.insert(pair);
        }
        self.selected_pairs_dirty = true;
    }

    pub fn is_type_selected(&self, t: VerifierResultType) -> bool {
        self.selected_types.contains(&t)
    }

    pub fn is_pair_selected(&self, pair: &BlockStatePair) -> bool {
        self.selected_pairs.contains(pair)
    }

    fn update_selected_pairs(&mut self) {
        self.update_counts_if_dirty();
        self.calculated_selected_pairs = self
            .counts_per_pair
            .keys()
            .filter(|p| self.selected_pairs.contains(*p) || self.selected_types.contains(&p.result))
            .cloned()
            .collect();
        self.selected_pairs_dirty = false;
        self.selected_positions_dirty = true;
    }

    fn update_selected_positions(&mut self) {
        if self.selected_pairs_dirty {
            self.update_selected_pairs();
        }
        let mut all = Vec::new();
        let mut chunks: Vec<_> = self.results_per_chunk.keys().copied().collect();
        chunks.sort();
        for chunk in chunks {
            let results = &self.results_per_chunk[&chunk];
            let mut pairs: Vec<_> = results.keys().filter(|p| self.calculated_selected_pairs.contains(*p)).collect();
            pairs.sort_by(|a, b| (a.result, &a.expected.name, &a.found.name).cmp(&(b.result, &b.expected.name, &b.found.name)));
            for pair in pairs {
                for pos in &results[pair] {
                    all.push(PairPosition { pair: pair.clone(), pos: *pos });
                }
            }
        }
        self.all_selected_positions = all;
        self.selected_positions_dirty = false;
        self.selected_closest_dirty = true;
    }

    /// `getClosestSelectedPositions` : au plus `max_positions` positions sélectionnées, les plus
    /// proches de `reference` d'abord. Le tri n'est refait que si la sélection a changé ou si
    /// `reference` s'est éloignée de plus de 16 blocs sur un axe.
    pub fn closest_selected_positions(&mut self, reference: Pos, max_positions: usize) -> &[PairPosition] {
        if self.selected_pairs_dirty {
            self.update_selected_pairs();
        }
        if self.selected_positions_dirty {
            self.update_selected_positions();
        }
        const HYSTERESIS: i32 = 16;
        let moved = self
            .last_sort_position
            .map(|l| (0..3).any(|i| (l[i] - reference[i]).abs() > HYSTERESIS))
            .unwrap_or(true);
        if self.selected_closest_dirty || moved {
            let dist = |p: Pos| -> i64 {
                (0..3).map(|i| (p[i] as i64 - reference[i] as i64).pow(2)).sum()
            };
            self.all_selected_positions.sort_by_key(|p| dist(p.pos));
            let end = max_positions.min(self.all_selected_positions.len());
            self.closest_selected_positions = self.all_selected_positions[..end].to_vec();
            self.selected_closest_dirty = false;
            self.last_sort_position = Some(reference);
        }
        &self.closest_selected_positions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, props: &[(&str, &str)]) -> BlockState {
        BlockState {
            name: format!("minecraft:{name}"),
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    struct MapWorld {
        blocks: HashMap<Pos, BlockState>,
        loaded: HashSet<ChunkPos>,
    }

    impl MapWorld {
        fn new(chunks: &[(i32, i32)]) -> Self {
            Self {
                blocks: HashMap::new(),
                loaded: chunks.iter().map(|(x, z)| ChunkPos::new(*x, *z)).collect(),
            }
        }
    }

    impl WorldView for MapWorld {
        fn block_at(&self, pos: Pos) -> Option<BlockState> {
            if !self.loaded.contains(&ChunkPos::of_block(pos)) {
                return None;
            }
            Some(self.blocks.get(&pos).cloned().unwrap_or_else(|| st("air", &[])))
        }
        fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool {
            self.loaded.contains(&chunk)
        }
    }

    /// Schéma de 5 blocs en ligne (x=0..4, y=0, z=0) dans une boîte de 6 de long.
    fn placed() -> PlacedSchematic {
        let mut p = PlacedSchematic::default();
        p.palette = vec![st("stone", &[]), st("oak_stairs", &[("facing", "north"), ("half", "bottom")])];
        for x in 0..4 {
            p.blocks.insert([x, 0, 0], 0);
        }
        p.blocks.insert([4, 0, 0], 1);
        p.boxes.push(("a".into(), IntBox { min: [0, 0, 0], max: [5, 0, 0] }));
        p
    }

    #[test]
    fn classification_matches_the_java_rules() {
        use VerifierResultType::*;
        let air = st("air", &[]);
        let stone = st("stone", &[]);
        let dirt = st("dirt", &[]);
        let water = st("water", &[("level", "0")]);
        assert_eq!(VerifierResultType::from(&stone, &stone, false), CorrectState);
        assert_eq!(VerifierResultType::from(&air, &air, false), CorrectState);
        assert_eq!(VerifierResultType::from(&stone, &air, false), Missing);
        assert_eq!(VerifierResultType::from(&stone, &dirt, false), WrongBlock);
        assert_eq!(
            VerifierResultType::from(&st("oak_stairs", &[("facing", "north")]), &st("oak_stairs", &[("facing", "east")]), false),
            WrongState
        );
        assert_eq!(VerifierResultType::from(&air, &stone, false), Extra);
        // fluides existants
        assert_eq!(VerifierResultType::from(&air, &water, false), Extra);
        assert_eq!(VerifierResultType::from(&air, &water, true), CorrectState);
        assert_eq!(VerifierResultType::from(&air, &stone, true), Extra);
        // tous les airs sont de l'air ; l'ordre des propriétés est sans effet
        assert_eq!(VerifierResultType::from(&air, &st("cave_air", &[]), false), CorrectState);
        assert_eq!(
            VerifierResultType::from(
                &st("oak_stairs", &[("facing", "north"), ("half", "top")]),
                &st("oak_stairs", &[("half", "top"), ("facing", "north")]),
                false
            ),
            CorrectState
        );
    }

    #[test]
    fn full_run_counts_every_category() {
        let placed = placed();
        let mut w = MapWorld::new(&[(0, 0)]);
        w.blocks.insert([0, 0, 0], st("stone", &[])); // correct
        // [1] manquant (air)
        w.blocks.insert([2, 0, 0], st("dirt", &[])); // mauvais bloc
        w.blocks.insert([3, 0, 0], st("stone", &[])); // correct
        w.blocks.insert([4, 0, 0], st("oak_stairs", &[("facing", "south"), ("half", "bottom")])); // mauvais état
        w.blocks.insert([5, 0, 0], st("cobblestone", &[])); // en trop (attendu : air)

        let mut v = SchematicVerifier::new("test");
        v.start(&placed, None);
        assert_eq!(v.status(), RunStatus::Running);
        assert_eq!(v.process(&placed, &w), 1);
        assert_eq!(v.status(), RunStatus::Finished);

        assert_eq!(v.total_position_count_for(VerifierResultType::CorrectState), 2); // x = 0 et x = 3
        assert_eq!(v.total_position_count_for(VerifierResultType::Missing), 1);
        assert_eq!(v.total_position_count_for(VerifierResultType::WrongBlock), 1);
        assert_eq!(v.total_position_count_for(VerifierResultType::WrongState), 1);
        assert_eq!(v.total_position_count_for(VerifierResultType::Extra), 1);

        let s = v.current_status();
        assert_eq!((s.processed_chunks, s.total_chunks), (1, 1));
        // 5 blocs attendus non vides ; 2 corrects
        assert_eq!((s.total_blocks, s.correct_blocks), (5, 2));
    }

    #[test]
    fn waits_for_unloaded_chunks_and_adjacent_ones_when_required() {
        let mut placed = PlacedSchematic::default();
        placed.palette = vec![st("stone", &[])];
        placed.blocks.insert([15, 0, 0], 0);
        placed.blocks.insert([16, 0, 0], 0);
        placed.boxes.push(("a".into(), IntBox { min: [15, 0, 0], max: [16, 0, 0] }));

        let mut w = MapWorld::new(&[(0, 0)]);
        let mut v = SchematicVerifier::new("t");
        v.start(&placed, None);
        assert_eq!(v.process(&placed, &w), 1); // chunk 0 prêt, chunk 1 non chargé
        assert_eq!(v.status(), RunStatus::Running);
        assert_eq!(v.current_status().processed_chunks, 1);

        w.loaded.insert(ChunkPos::new(1, 0));
        assert_eq!(v.process(&placed, &w), 1);
        assert_eq!(v.status(), RunStatus::Finished);

        // avec les chunks voisins exigés, il faut aussi le chunk (-1, *) et (*, ±1)
        let mut v2 = SchematicVerifier::new("t2");
        v2.require_adjacent_chunks = true;
        v2.start(&placed, None);
        assert_eq!(v2.process(&placed, &w), 0);
        for cx in -1..=2 {
            for cz in -1..=1 {
                w.loaded.insert(ChunkPos::new(cx, cz));
            }
        }
        assert_eq!(v2.process(&placed, &w), 2);
        assert_eq!(v2.status(), RunStatus::Finished);
    }

    #[test]
    fn start_pause_stop_and_resume_keep_results() {
        let placed = placed();
        let w = MapWorld::new(&[(0, 0)]);
        let mut v = SchematicVerifier::new("t");
        v.start(&placed, None);
        v.start(&placed, None); // second appel : pause
        assert_eq!(v.status(), RunStatus::Paused);
        assert_eq!(v.process(&placed, &w), 0); // en pause : rien n'est traité
        v.start(&placed, None); // reprise sans repartir de zéro
        assert_eq!(v.status(), RunStatus::Running);
        v.process(&placed, &w);
        assert_eq!(v.status(), RunStatus::Finished);
        assert!(v.has_data());
        v.stop();
        assert_eq!(v.status(), RunStatus::Stopped);
        assert!(v.has_data()); // stop garde les résultats
        v.reset();
        assert!(!v.has_data());
    }

    #[test]
    fn selection_and_closest_positions() {
        let mut placed = PlacedSchematic::default();
        placed.palette = vec![st("stone", &[])];
        for x in 0..10 {
            placed.blocks.insert([x * 4, 0, 0], 0);
        }
        placed.boxes.push(("a".into(), IntBox { min: [0, 0, 0], max: [39, 0, 0] }));
        let w = MapWorld::new(&[(0, 0), (1, 0), (2, 0)]); // tout est manquant
        let mut v = SchematicVerifier::new("t");
        v.start(&placed, None);
        v.process(&placed, &w);

        assert!(v.closest_selected_positions([0, 0, 0], 3).is_empty()); // rien de sélectionné
        v.toggle_type_selected(VerifierResultType::Missing);
        assert!(v.is_type_selected(VerifierResultType::Missing));
        let c: Vec<Pos> = v.closest_selected_positions([13, 0, 0], 3).iter().map(|p| p.pos).collect();
        // blocs en x = 0,4,8,12,… ; les plus proches de x=13 : 12 (d=1), 16 (d=3), 8 (d=5)
        assert_eq!(c, vec![[12, 0, 0], [16, 0, 0], [8, 0, 0]]);

        // le tri n'est pas refait pour un petit déplacement (hystérésis de 16)
        let again: Vec<Pos> = v.closest_selected_positions([20, 0, 0], 3).iter().map(|p| p.pos).collect();
        assert_eq!(again, c);
        // ... mais l'est au-delà
        let far: Vec<Pos> = v.closest_selected_positions([100, 0, 0], 2).iter().map(|p| p.pos).collect();
        assert_eq!(far, vec![[36, 0, 0], [32, 0, 0]]);

        // ignorer une paire ne retire pas ses positions de la sélection déjà calculée tant
        // qu'elle n'est pas recalculée ; désélectionner le type vide la sélection
        v.toggle_type_selected(VerifierResultType::Missing);
        assert!(v.closest_selected_positions([0, 0, 0], 5).is_empty());
    }

    #[test]
    fn ignored_pairs_are_hidden_from_the_pair_list() {
        let placed = placed();
        let w = MapWorld::new(&[(0, 0)]);
        let mut v = SchematicVerifier::new("t");
        v.start(&placed, None);
        v.process(&placed, &w);
        let before = v.non_ignored_block_pairs();
        assert!(before.iter().any(|p| p.pair.result == VerifierResultType::Missing));
        let first = before[0].pair.clone();
        v.ignore_state_pair(first.clone());
        assert!(v.has_ignored_pairs());
        assert!(!v.non_ignored_block_pairs().iter().any(|p| p.pair == first));
        v.reset_ignored();
        assert_eq!(v.non_ignored_block_pairs().len(), before.len());
    }

    #[test]
    fn category_visibility_defaults_to_incorrect_types() {
        let mut v = SchematicVerifier::new("t");
        assert_eq!(v.visible_categories_count(), 4);
        assert!(!v.is_category_visible(VerifierResultType::CorrectState));
        v.toggle_category_visible(VerifierResultType::CorrectState);
        assert!(v.is_category_visible(VerifierResultType::CorrectState));
    }
}
