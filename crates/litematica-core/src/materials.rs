//! Liste de matériaux : port de `litematica.materials` (`MaterialCache`, `MaterialListUtils`,
//! `MaterialListEntry`, `MaterialListSorter`, `MaterialListBase`) et du comptage de
//! `TaskCountBlocksPlacement`.
//!
//! Écart voulu avec le Java : `MaterialCache` pose chaque état dans un monde temporaire et demande
//! au jeu son objet de « pick block ». Sunrise n'offre cette requête que pour un bloc réel du
//! monde ; on part donc de `Block.asItem` (`BlockItems`, fourni par l'hôte) et on reprend les
//! exceptions du Java, adaptées aux identifiants actuels (voir `items_for_state`).

use crate::litematic::{BlockState, Litematic};
use crate::placement::PlacedSchematic;
use crate::position::Pos;
use crate::verifier::WorldView;
use std::cmp::Ordering;
use std::collections::HashMap;

const MC: &str = "minecraft:";

/// Objet et quantité.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ItemCount {
    pub item: String,
    pub count: u64,
}

impl ItemCount {
    fn new(item: &str, count: u64) -> Self {
        let item = if item.contains(':') { item.to_string() } else { format!("{MC}{item}") };
        Self { item, count }
    }
}

/// `Block.asItem` : objet associé à un bloc. `None` ou `minecraft:air` = aucun objet.
pub trait BlockItems {
    fn block_item(&self, block: &str) -> Option<String>;
}

/// Associations usuelles quand l'hôte n'est pas disponible (tests, outils hors jeu).
/// Les blocs sans objet donnent `minecraft:air`, comme `Block.asItem`.
#[derive(Debug, Default, Clone, Copy)]
pub struct StaticBlockItems;

impl BlockItems for StaticBlockItems {
    fn block_item(&self, block: &str) -> Option<String> {
        let Some(short) = block.strip_prefix(MC) else { return Some(block.to_string()) };
        let item = match short {
            "wall_torch" => "torch".to_string(),
            "redstone_wall_torch" => "redstone_torch".to_string(),
            "soul_wall_torch" => "soul_torch".to_string(),
            "redstone_wire" => "redstone".to_string(),
            "tripwire" => "string".to_string(),
            "wheat" => "wheat_seeds".to_string(),
            "carrots" => "carrot".to_string(),
            "potatoes" => "potato".to_string(),
            "beetroots" => "beetroot_seeds".to_string(),
            "cocoa" => "cocoa_beans".to_string(),
            "pumpkin_stem" => "pumpkin_seeds".to_string(),
            "melon_stem" => "melon_seeds".to_string(),
            "sweet_berry_bush" => "sweet_berries".to_string(),
            "torchflower_crop" => "torchflower_seeds".to_string(),
            "pitcher_crop" => "pitcher_pod".to_string(),
            "fire" | "soul_fire" | "bubble_column" | "frosted_ice" | "moving_piston"
            | "piston_head" | "nether_portal" | "end_portal" | "end_gateway" | "water" | "lava"
            | "farmland" | "tall_seagrass" | "kelp_plant" | "cave_vines" | "cave_vines_plant"
            | "weeping_vines_plant" | "twisting_vines_plant" | "bamboo_sapling"
            | "big_dripleaf_stem" | "attached_pumpkin_stem" | "attached_melon_stem"
            | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" | "powder_snow" => {
                "air".to_string()
            }
            s if s.contains("_wall_") => s.replacen("_wall_", "_", 1),
            s => s.to_string(),
        };
        Some(format!("{MC}{item}"))
    }
}

/// Blocs sans objet dont le « pick block » donne tout de même un objet
/// (`getCloneItemStack`), repris ici faute de requête équivalente dans l'API de Sunrise.
const NO_ITEM_BUT_CLONE: &[(&str, &str)] = &[
    ("tall_seagrass", "seagrass"),
    ("kelp_plant", "kelp"),
    ("cave_vines", "glow_berries"),
    ("cave_vines_plant", "glow_berries"),
    ("weeping_vines_plant", "weeping_vines"),
    ("twisting_vines_plant", "twisting_vines"),
    ("bamboo_sapling", "bamboo"),
    ("big_dripleaf_stem", "big_dripleaf"),
    ("attached_pumpkin_stem", "pumpkin_seeds"),
    ("attached_melon_stem", "melon_seeds"),
    ("water_cauldron", "cauldron"),
    ("lava_cauldron", "cauldron"),
    ("powder_snow_cauldron", "cauldron"),
    ("powder_snow", "powder_snow_bucket"),
];

/// Propriétés qui donnent le nombre d'objets d'un seul bloc (bougies, cornichons de mer…).
const COUNT_PROPERTIES: &[(&str, &str)] = &[
    ("candle", "candles"),
    ("sea_pickle", "pickles"),
    ("turtle_egg", "eggs"),
    ("pink_petals", "flower_amount"),
    ("wildflowers", "flower_amount"),
    ("leaf_litter", "segment_amount"),
    ("snow", "layers"),
];

fn is_candle(short: &str) -> bool {
    short == "candle" || short.ends_with("_candle")
}

/// `MaterialCache` : objets nécessaires pour construire un état de bloc.
pub struct MaterialCache<R: BlockItems> {
    resolver: R,
    cache: HashMap<BlockState, Vec<ItemCount>>,
}

impl<R: BlockItems> MaterialCache<R> {
    pub fn new(resolver: R) -> Self {
        Self { resolver, cache: HashMap::new() }
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    fn base_item(&self, block: &str) -> Option<String> {
        self.resolver
            .block_item(block)
            .filter(|i| i != "minecraft:air" && !i.is_empty())
    }

    /// `getItems` : objets pour **un** bloc de cet état (vide si aucun).
    pub fn items_for_state(&mut self, state: &BlockState) -> Vec<ItemCount> {
        if let Some(v) = self.cache.get(state) {
            return v.clone();
        }
        let v = self.compute(state);
        self.cache.insert(state.clone(), v.clone());
        v
    }

    fn compute(&self, state: &BlockState) -> Vec<ItemCount> {
        if state.is_air() {
            return vec![];
        }
        let Some(short) = state.name.strip_prefix(MC) else {
            // Bloc d'un autre mod : son objet d'après l'hôte, sinon le même identifiant.
            let item = self.base_item(&state.name).unwrap_or_else(|| state.name.clone());
            return vec![ItemCount::new(&item, 1)];
        };

        // `getStateToItemOverride`
        match short {
            "piston_head" | "moving_piston" | "nether_portal" | "end_portal" | "end_gateway" => {
                return vec![]
            }
            "farmland" => return vec![ItemCount::new("dirt", 1)],
            "water" | "lava" => {
                // niveau 0 = source : le seau ; sinon de l'eau/lave qui coule, sans objet
                return if state.property("level").unwrap_or("0") == "0" {
                    vec![ItemCount::new(&format!("{short}_bucket"), 1)]
                } else {
                    vec![]
                };
            }
            _ => {}
        }
        // moitié haute d'une porte ou d'une plante double ; tête d'un lit
        if state.property("half") == Some("upper") {
            return vec![];
        }
        if short.ends_with("_bed") && state.property("part") == Some("head") {
            return vec![];
        }
        // pots de fleurs : le pot et la plante (`requiresMultipleItems` / `getItems`)
        if let Some(plant) = short.strip_prefix("potted_") {
            let plant = plant.strip_suffix("_bush").filter(|p| p.ends_with("azalea")).unwrap_or(plant);
            let plant_block = format!("{MC}{plant}");
            let plant_item = self.base_item(&plant_block).unwrap_or(plant_block);
            return vec![ItemCount::new("flower_pot", 1), ItemCount::new(&plant_item, 1)];
        }
        // gâteau à bougie : les deux sont nécessaires pour le reconstruire
        if let Some(candle) = short.strip_suffix("_cake").filter(|c| is_candle(c)) {
            return vec![ItemCount::new(candle, 1), ItemCount::new("cake", 1)];
        }

        let item = NO_ITEM_BUT_CLONE
            .iter()
            .find(|(b, _)| *b == short)
            .map(|(_, i)| format!("{MC}{i}"))
            .or_else(|| self.base_item(&state.name));
        let Some(item) = item else { return vec![] };

        // `overrideStackSize` : dalle double = 2, couches de neige = nombre de couches ;
        // ajouts pour les blocs qui n'existaient pas en 1.12 (bougies, œufs, cornichons…)
        let mut count = 1u64;
        if short.ends_with("_slab") && state.property("type") == Some("double") {
            count = 2;
        } else if let Some((_, prop)) = COUNT_PROPERTIES
            .iter()
            .find(|(b, _)| *b == short || (*b == "candle" && is_candle(short)))
        {
            if let Some(n) = state.property(prop).and_then(|v| v.parse::<u64>().ok()) {
                count = n.max(1);
            }
        }
        vec![ItemCount::new(&item, count)]
    }
}

/// `MaterialListEntry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialEntry {
    pub item: String,
    pub total: u64,
    pub missing: u64,
    pub mismatched: u64,
    pub available: u64,
}

/// `convertStatesToStacks` : compte des états → compte des objets.
fn convert_states_to_items<R: BlockItems>(
    states: &HashMap<BlockState, u64>,
    cache: &mut MaterialCache<R>,
) -> HashMap<String, u64> {
    let mut out: HashMap<String, u64> = HashMap::new();
    for (state, n) in states {
        for it in cache.items_for_state(state) {
            *out.entry(it.item).or_insert(0) += n * it.count;
        }
    }
    out
}

/// `MaterialListUtils.getMaterialList`. Le résultat est trié par objet pour rester stable ;
/// `available` est à 0 (voir `update_available_counts`).
pub fn get_material_list<R: BlockItems>(
    total: &HashMap<BlockState, u64>,
    missing: &HashMap<BlockState, u64>,
    mismatch: &HashMap<BlockState, u64>,
    cache: &mut MaterialCache<R>,
) -> Vec<MaterialEntry> {
    let t = convert_states_to_items(total, cache);
    let m = convert_states_to_items(missing, cache);
    let mm = convert_states_to_items(mismatch, cache);
    let mut list: Vec<MaterialEntry> = t
        .into_iter()
        .map(|(item, total)| MaterialEntry {
            missing: m.get(&item).copied().unwrap_or(0),
            mismatched: mm.get(&item).copied().unwrap_or(0),
            available: 0,
            item,
            total,
        })
        .collect();
    list.sort_by(|a, b| a.item.cmp(&b.item));
    list
}

/// `MaterialListUtils.createMaterialListFor` : liste d'un schéma (ou de certaines de ses régions).
/// Tout est « manquant », comme dans le Java.
pub fn create_material_list_for<R: BlockItems>(
    schematic: &Litematic,
    regions: Option<&[String]>,
    cache: &mut MaterialCache<R>,
) -> Vec<MaterialEntry> {
    let mut counts: HashMap<BlockState, u64> = HashMap::new();
    for region in &schematic.regions {
        if let Some(names) = regions {
            if !names.contains(&region.name) {
                continue;
            }
        }
        let mut per_palette = vec![0u64; region.palette.len()];
        for b in &region.blocks {
            per_palette[*b as usize] += 1;
        }
        for (state, n) in region.palette.iter().zip(per_palette) {
            // les entrées de palette périmées (0 bloc) sont ignorées
            if n > 0 {
                *counts.entry(state.clone().normalized()).or_insert(0) += n;
            }
        }
    }
    get_material_list(&counts, &counts, &HashMap::new(), cache)
}

/// Comptes d'un placement face au monde (`TaskCountBlocksPlacement.countAtPosition`).
#[derive(Debug, Default, Clone)]
pub struct PlacementCounts {
    pub total: HashMap<BlockState, u64>,
    pub missing: HashMap<BlockState, u64>,
    pub mismatch: HashMap<BlockState, u64>,
}

/// Compte, pour chaque bloc non vide du placement : le total ; « manquant » si le monde a de
/// l'air ; « différent » (et manquant) si le bloc du monde n'est pas le bon. Avec `ignore_state`,
/// seul le type de bloc compte (`MATERIAL_LIST_IGNORE_BLOCK_STATE`). Une position dont le chunk
/// n'est pas chargé est ignorée. `filter` limite les positions (couches de rendu).
///
/// Écart avec le Java : on parcourt les blocs du placement et non les boîtes, une position
/// couverte par deux sous-régions n'est donc comptée qu'une fois.
pub fn count_placement(
    placed: &PlacedSchematic,
    world: &dyn WorldView,
    ignore_state: bool,
    filter: Option<&dyn Fn(Pos) -> bool>,
) -> PlacementCounts {
    let mut c = PlacementCounts::default();
    let void = BlockState::new("minecraft:structure_void");
    let all = placed
        .blocks
        .iter()
        .map(|(p, i)| (*p, &placed.palette[*i as usize]))
        .chain(placed.structure_void.iter().map(|p| (*p, &void)));
    for (pos, expected) in all {
        if filter.is_some_and(|f| !f(pos)) {
            continue;
        }
        let Some(found) = world.block_at(pos) else { continue };
        *c.total.entry(expected.clone()).or_insert(0) += 1;
        if found.name == "minecraft:air" {
            *c.missing.entry(expected.clone()).or_insert(0) += 1;
        } else {
            let differs = if ignore_state { found.name != expected.name } else { !found.same_state(expected) };
            if differs {
                *c.missing.entry(expected.clone()).or_insert(0) += 1;
                *c.mismatch.entry(expected.clone()).or_insert(0) += 1;
            }
        }
    }
    c
}

/// `MaterialListUtils.updateAvailableCounts` : quantités présentes dans l'inventaire du joueur.
pub fn update_available_counts(list: &mut [MaterialEntry], inventory: &HashMap<String, u64>) {
    for e in list {
        e.available = inventory.get(&e.item).copied().unwrap_or(0);
    }
}

/// `MaterialListBase.SortCriteria`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortCriteria {
    Name,
    CountTotal,
    CountMissing,
    CountAvailable,
}

impl SortCriteria {
    /// `fromStringStatic` : insensible à la casse, `CountTotal` par défaut.
    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_uppercase().as_str() {
            "NAME" => SortCriteria::Name,
            "COUNT_MISSING" => SortCriteria::CountMissing,
            "COUNT_AVAILABLE" => SortCriteria::CountAvailable,
            _ => SortCriteria::CountTotal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            SortCriteria::Name => "NAME",
            SortCriteria::CountTotal => "COUNT_TOTAL",
            SortCriteria::CountMissing => "COUNT_MISSING",
            SortCriteria::CountAvailable => "COUNT_AVAILABLE",
        }
    }
}

/// Nom affiché par défaut d'un objet : identifiant sans espace de noms, `_` → espace.
pub fn default_display_name(item: &str) -> String {
    item.rsplit(':').next().unwrap_or(item).replace('_', " ")
}

/// Liste de matériaux avec ses réglages (`MaterialListBase`).
#[derive(Debug, Clone)]
pub struct MaterialList {
    all: Vec<MaterialEntry>,
    pre_filtered: Vec<MaterialEntry>,
    filtered: Vec<MaterialEntry>,
    ignored: Vec<String>,
    sort_criteria: SortCriteria,
    reverse: bool,
    hide_available: bool,
    multiplier: u64,
    count_total: u64,
    count_missing: u64,
    count_mismatched: u64,
}

impl Default for MaterialList {
    fn default() -> Self {
        Self {
            all: vec![],
            pre_filtered: vec![],
            filtered: vec![],
            ignored: vec![],
            sort_criteria: SortCriteria::CountTotal,
            reverse: false,
            hide_available: false,
            multiplier: 1,
            count_total: 0,
            count_missing: 0,
            count_mismatched: 0,
        }
    }
}

impl MaterialList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sort_criteria(&self) -> SortCriteria {
        self.sort_criteria
    }
    pub fn sort_in_reverse(&self) -> bool {
        self.reverse
    }
    pub fn hide_available(&self) -> bool {
        self.hide_available
    }
    pub fn multiplier(&self) -> u64 {
        self.multiplier
    }
    pub fn count_total(&self) -> u64 {
        self.count_total
    }
    pub fn count_missing(&self) -> u64 {
        self.count_missing
    }
    pub fn count_mismatched(&self) -> u64 {
        self.count_mismatched
    }
    pub fn all_materials(&self) -> &[MaterialEntry] {
        &self.all
    }

    /// `setMaterialListEntries`.
    pub fn set_entries(&mut self, list: Vec<MaterialEntry>) {
        self.all = list;
        self.refresh_pre_filtered();
        self.update_counts();
    }

    /// `refreshPreFilteredList` : tout sauf les entrées ignorées.
    pub fn refresh_pre_filtered(&mut self) {
        self.pre_filtered = self.all.iter().filter(|e| !self.ignored.contains(&e.item)).cloned().collect();
    }

    /// `getFilteredMaterials`.
    pub fn filtered_materials(&mut self, refresh: bool) -> &[MaterialEntry] {
        if self.hide_available {
            self.missing_materials(refresh)
        } else {
            &self.pre_filtered
        }
    }

    /// `getMissingMaterials`.
    pub fn missing_materials(&mut self, refresh: bool) -> &[MaterialEntry] {
        if refresh {
            self.re_create_filtered_list();
        }
        &self.filtered
    }

    /// `reCreateFilteredList` : garde les entrées dont l'inventaire ne couvre pas le manque ;
    /// avec `hide_available`, retire aussi les autres de la liste pré-filtrée.
    pub fn re_create_filtered_list(&mut self) {
        self.filtered.clear();
        let mut i = 0;
        while i < self.pre_filtered.len() {
            let entry = self.pre_filtered[i].clone();
            if entry.available < self.multiplied_missing_count(&entry) {
                self.filtered.push(entry);
            } else if self.hide_available {
                self.pre_filtered.remove(i);
                continue;
            }
            i += 1;
        }
    }

    /// `getMultipliedMissingCount`.
    pub fn multiplied_missing_count(&self, entry: &MaterialEntry) -> u64 {
        if self.multiplier > 1 {
            (self.multiplier - 1) * entry.total + entry.missing
        } else {
            entry.missing
        }
    }

    pub fn ignore_entry(&mut self, item: &str) {
        if !self.ignored.iter().any(|i| i == item) {
            self.ignored.push(item.to_string());
        }
        self.pre_filtered.retain(|e| e.item != item);
        self.re_create_filtered_list();
    }

    pub fn clear_ignored(&mut self) {
        self.ignored.clear();
        self.refresh_pre_filtered();
        self.re_create_filtered_list();
    }

    /// `setSortCriteria` : un second choix du même critère inverse l'ordre.
    pub fn set_sort_criteria(&mut self, criteria: SortCriteria) {
        if self.sort_criteria == criteria {
            self.reverse = !self.reverse;
        } else {
            self.sort_criteria = criteria;
            self.reverse = criteria == SortCriteria::Name;
        }
    }

    pub fn set_hide_available(&mut self, hide: bool) {
        self.hide_available = hide;
    }

    /// `setMultiplier` : borné à `1..=i32::MAX`.
    pub fn set_multiplier(&mut self, multiplier: i64) {
        self.multiplier = multiplier.clamp(1, i32::MAX as i64) as u64;
    }

    /// `updateCounts`.
    pub fn update_counts(&mut self) {
        self.count_total = self.all.iter().map(|e| e.total).sum();
        self.count_missing = self.all.iter().map(|e| e.missing).sum();
        self.count_mismatched = self.all.iter().map(|e| e.mismatched).sum();
    }

    /// `MaterialListSorter.compare`.
    pub fn compare(&self, a: &MaterialEntry, b: &MaterialEntry, name_of: &dyn Fn(&str) -> String) -> Ordering {
        let name_cmp = name_of(&a.item).cmp(&name_of(&b.item));
        let by_count = |x: u64, y: u64| {
            if x == y {
                name_cmp
            } else if (x > y) != self.reverse {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        };
        match self.sort_criteria {
            SortCriteria::CountTotal => by_count(a.total, b.total),
            SortCriteria::CountMissing => by_count(a.missing, b.missing),
            SortCriteria::CountAvailable => by_count(a.available, b.available),
            SortCriteria::Name => {
                if self.reverse {
                    name_cmp
                } else {
                    name_cmp.reverse()
                }
            }
        }
    }

    /// Entrées filtrées, dans l'ordre du tri courant.
    pub fn sorted(&mut self, name_of: &dyn Fn(&str) -> String) -> Vec<MaterialEntry> {
        let mut v = self.filtered_materials(false).to_vec();
        v.sort_by(|a, b| self.compare(a, b, name_of));
        v
    }

    /// `getMaterialListDump` : titres et lignes (objet, total, manquant, disponible).
    pub fn dump(&mut self, name_of: &dyn Fn(&str) -> String) -> (Vec<String>, Vec<Vec<String>>) {
        let multiplier = self.multiplier;
        let rows = self
            .sorted(name_of)
            .into_iter()
            .map(|e| {
                let total = e.total * multiplier;
                let missing = if multiplier > 1 { total } else { e.missing };
                vec![name_of(&e.item), total.to_string(), missing.to_string(), e.available.to_string()]
            })
            .collect();
        let total_title = if multiplier > 1 { format!("Total (x{multiplier})") } else { "Total".to_string() };
        (vec!["Item".into(), total_title, "Missing".into(), "Available".into()], rows)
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

    fn items(name: &str, props: &[(&str, &str)]) -> Vec<(String, u64)> {
        MaterialCache::new(StaticBlockItems)
            .items_for_state(&st(name, props))
            .into_iter()
            .map(|i| (i.item.trim_start_matches(MC).to_string(), i.count))
            .collect()
    }

    #[test]
    fn plain_blocks_give_their_item() {
        assert_eq!(items("stone", &[]), vec![("stone".to_string(), 1)]);
        assert!(items("air", &[]).is_empty());
        assert!(items("cave_air", &[]).is_empty());
    }

    #[test]
    fn java_overrides() {
        assert!(items("piston_head", &[]).is_empty());
        assert!(items("nether_portal", &[]).is_empty());
        assert_eq!(items("farmland", &[("moisture", "7")]), vec![("dirt".to_string(), 1)]);
        assert_eq!(items("water", &[("level", "0")]), vec![("water_bucket".to_string(), 1)]);
        assert!(items("water", &[("level", "3")]).is_empty());
        assert_eq!(items("lava", &[("level", "0")]), vec![("lava_bucket".to_string(), 1)]);
        assert!(items("oak_door", &[("half", "upper")]).is_empty());
        assert_eq!(items("oak_door", &[("half", "lower")]), vec![("oak_door".to_string(), 1)]);
        assert!(items("red_bed", &[("part", "head")]).is_empty());
        assert_eq!(items("red_bed", &[("part", "foot")]), vec![("red_bed".to_string(), 1)]);
        assert!(items("sunflower", &[("half", "upper")]).is_empty());
        // les escaliers utilisent half=top/bottom : jamais ignorés
        assert_eq!(items("oak_stairs", &[("half", "top")]), vec![("oak_stairs".to_string(), 1)]);
    }

    #[test]
    fn stack_size_overrides() {
        assert_eq!(items("oak_slab", &[("type", "double")]), vec![("oak_slab".to_string(), 2)]);
        assert_eq!(items("oak_slab", &[("type", "top")]), vec![("oak_slab".to_string(), 1)]);
        assert_eq!(items("snow", &[("layers", "5")]), vec![("snow".to_string(), 5)]);
        assert_eq!(items("snow_block", &[]), vec![("snow_block".to_string(), 1)]);
        assert_eq!(items("red_candle", &[("candles", "3")]), vec![("red_candle".to_string(), 3)]);
        assert_eq!(items("sea_pickle", &[("pickles", "4")]), vec![("sea_pickle".to_string(), 4)]);
    }

    #[test]
    fn flower_pots_need_two_items() {
        assert_eq!(
            items("potted_oak_sapling", &[]),
            vec![("flower_pot".to_string(), 1), ("oak_sapling".to_string(), 1)]
        );
        assert_eq!(
            items("potted_flowering_azalea_bush", &[]),
            vec![("flower_pot".to_string(), 1), ("flowering_azalea".to_string(), 1)]
        );
        assert_eq!(
            items("white_candle_cake", &[("lit", "false")]),
            vec![("white_candle".to_string(), 1), ("cake".to_string(), 1)]
        );
    }

    #[test]
    fn variants_without_their_own_item() {
        assert_eq!(items("wall_torch", &[("facing", "north")]), vec![("torch".to_string(), 1)]);
        assert_eq!(items("oak_wall_sign", &[]), vec![("oak_sign".to_string(), 1)]);
        assert_eq!(items("wheat", &[("age", "7")]), vec![("wheat_seeds".to_string(), 1)]);
        assert_eq!(items("tall_seagrass", &[("half", "lower")]), vec![("seagrass".to_string(), 1)]);
        assert!(items("tall_seagrass", &[("half", "upper")]).is_empty());
        assert_eq!(items("water_cauldron", &[("level", "2")]), vec![("cauldron".to_string(), 1)]);
    }

    struct MapWorld(HashMap<Pos, BlockState>);
    impl WorldView for MapWorld {
        fn block_at(&self, pos: Pos) -> Option<BlockState> {
            self.0.get(&pos).cloned()
        }
        fn is_chunk_loaded(&self, _chunk: crate::position::ChunkPos) -> bool {
            true
        }
    }

    #[test]
    fn schematic_list_counts_states_and_skips_air() {
        use crate::litematic::Region;
        let mut r = Region {
            name: "a".into(),
            position: [0; 3],
            size: [3, 1, 1],
            palette: vec![BlockState::new("minecraft:air")],
            blocks: vec![0; 3],
            tile_entities: vec![],
            entities: vec![],
            pending_block_ticks: vec![],
            pending_fluid_ticks: vec![],
        };
        r.set_block(0, 0, 0, st("stone", &[]));
        r.set_block(1, 0, 0, st("oak_slab", &[("type", "double")]));
        let lit = Litematic {
            data_version: 0,
            version: 6,
            metadata: crate::litematic::Metadata {
                name: String::new(),
                author: String::new(),
                description: String::new(),
                time_created: 0,
                time_modified: 0,
                total_volume: 0,
                total_blocks: 0,
                enclosing_size: [0; 3],
            },
            regions: vec![r],
        };
        let mut cache = MaterialCache::new(StaticBlockItems);
        let list = create_material_list_for(&lit, None, &mut cache);
        let get = |i: &str| list.iter().find(|e| e.item == format!("minecraft:{i}")).cloned();
        assert_eq!(get("stone").unwrap().total, 1);
        assert_eq!(get("oak_slab").unwrap().total, 2);
        assert_eq!(get("oak_slab").unwrap().missing, 2);
        assert!(get("air").is_none());
        assert!(create_material_list_for(&lit, Some(&["autre".to_string()]), &mut cache).is_empty());
    }

    #[test]
    fn placement_counts_missing_and_mismatched() {
        let mut placed = PlacedSchematic::default();
        placed.palette = vec![st("stone", &[]), st("oak_stairs", &[("facing", "north")])];
        placed.blocks.insert([0, 0, 0], 0); // monde : air  → manquant
        placed.blocks.insert([1, 0, 0], 0); // monde : pierre → bon
        placed.blocks.insert([2, 0, 0], 0); // monde : terre → différent
        placed.blocks.insert([3, 0, 0], 1); // monde : escalier sud → différent d'état
        placed.blocks.insert([4, 0, 0], 0); // chunk non chargé → ignoré
        let mut w = HashMap::new();
        w.insert([0, 0, 0], BlockState::new("minecraft:air"));
        w.insert([1, 0, 0], st("stone", &[]));
        w.insert([2, 0, 0], st("dirt", &[]));
        w.insert([3, 0, 0], st("oak_stairs", &[("facing", "south")]));
        let world = MapWorld(w);

        let c = count_placement(&placed, &world, false, None);
        assert_eq!(c.total[&st("stone", &[])], 3);
        assert_eq!(c.missing[&st("stone", &[])], 2);
        assert_eq!(c.mismatch[&st("stone", &[])], 1);
        assert_eq!(c.mismatch[&st("oak_stairs", &[("facing", "north")])], 1);

        let ignoring = count_placement(&placed, &world, true, None);
        assert!(!ignoring.mismatch.contains_key(&st("oak_stairs", &[("facing", "north")])));

        let only_first = count_placement(&placed, &world, false, Some(&|p: Pos| p[0] == 0));
        assert_eq!(only_first.total[&st("stone", &[])], 1);
    }

    fn entry(item: &str, total: u64, missing: u64, available: u64) -> MaterialEntry {
        MaterialEntry { item: format!("minecraft:{item}"), total, missing, mismatched: 0, available }
    }

    #[test]
    fn sorting_follows_the_java_comparator() {
        let mut l = MaterialList::new();
        l.set_entries(vec![entry("b", 5, 5, 0), entry("a", 5, 5, 0), entry("c", 9, 1, 0)]);
        let order = |l: &mut MaterialList| -> Vec<String> {
            l.sorted(&default_display_name).into_iter().map(|e| default_display_name(&e.item)).collect()
        };
        // COUNT_TOTAL décroissant, égalité départagée par le nom croissant
        assert_eq!(order(&mut l), vec!["c", "a", "b"]);
        l.set_sort_criteria(SortCriteria::CountTotal); // même critère : inverse
        assert_eq!(order(&mut l), vec!["a", "b", "c"]);
        // NAME : reverse=true au départ → croissant ; un second choix l'inverse
        l.set_sort_criteria(SortCriteria::Name);
        assert!(l.sort_in_reverse());
        assert_eq!(order(&mut l), vec!["a", "b", "c"]);
        l.set_sort_criteria(SortCriteria::Name);
        assert_eq!(order(&mut l), vec!["c", "b", "a"]);
        assert_eq!(SortCriteria::from_name("count_missing"), SortCriteria::CountMissing);
        assert_eq!(SortCriteria::from_name("n'importe quoi"), SortCriteria::CountTotal);
    }

    #[test]
    fn multiplier_hide_available_and_ignore() {
        let mut l = MaterialList::new();
        l.set_entries(vec![entry("a", 10, 10, 10), entry("b", 10, 4, 3), entry("c", 1, 0, 0)]);
        assert_eq!((l.count_total(), l.count_missing()), (21, 14));

        // avec multiplicateur 3 : (3-1)*10 + 4 = 24 manquants pour b
        l.set_multiplier(3);
        assert_eq!(l.multiplied_missing_count(&entry("b", 10, 4, 3)), 24);
        l.set_multiplier(0);
        assert_eq!(l.multiplier(), 1);

        l.set_hide_available(true);
        let items: Vec<_> = l.filtered_materials(true).iter().map(|e| e.item.clone()).collect();
        // a est couvert (10 >= 10), c n'a rien à fournir (0 >= 0) ; seul b manque
        assert_eq!(items, vec!["minecraft:b"]);
        // et a, c ont été retirés de la liste pré-filtrée
        l.set_hide_available(false);
        assert_eq!(l.filtered_materials(false).len(), 1);

        l.clear_ignored();
        l.set_entries(vec![entry("a", 1, 1, 0), entry("b", 1, 1, 0)]);
        l.ignore_entry("minecraft:a");
        assert_eq!(l.filtered_materials(false).len(), 1);
        l.clear_ignored();
        assert_eq!(l.filtered_materials(false).len(), 2);
    }

    #[test]
    fn dump_columns_and_multiplier() {
        let mut l = MaterialList::new();
        l.set_entries(vec![entry("stone", 4, 2, 1)]);
        l.set_multiplier(2);
        let (titles, rows) = l.dump(&default_display_name);
        assert_eq!(titles, vec!["Item", "Total (x2)", "Missing", "Available"]);
        assert_eq!(rows, vec![vec!["stone", "8", "8", "1"]]);
    }

    #[test]
    fn available_counts_come_from_the_inventory() {
        let mut list = vec![entry("stone", 4, 4, 0)];
        let mut inv = HashMap::new();
        inv.insert("minecraft:stone".to_string(), 64);
        update_available_counts(&mut list, &inv);
        assert_eq!(list[0].available, 64);
    }
}
