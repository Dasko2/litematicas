//! Format de fichier `.litematic` : NBT compressé en gzip.
//!
//! Disposition des blocs d'une région : l'index vaut `(y * |sz| + z) * |sx| + x`,
//! les indices de palette sont empaquetés sur `max(2, ceil(log2(taille palette)))`
//! bits, à la suite, sans bourrage, et peuvent chevaucher deux `long`.

use crate::nbt::{self, Compound, NbtError, Tag};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;

#[derive(Debug)]
pub enum LitematicError {
    Io(std::io::Error),
    Nbt(NbtError),
    Missing(&'static str),
    Invalid(String),
}

impl fmt::Display for LitematicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LitematicError::Io(e) => write!(f, "erreur d'entrée/sortie : {e}"),
            LitematicError::Nbt(e) => write!(f, "NBT invalide : {e}"),
            LitematicError::Missing(k) => write!(f, "champ manquant : {k}"),
            LitematicError::Invalid(m) => write!(f, "fichier invalide : {m}"),
        }
    }
}

impl std::error::Error for LitematicError {}

impl From<std::io::Error> for LitematicError {
    fn from(e: std::io::Error) -> Self {
        LitematicError::Io(e)
    }
}
impl From<NbtError> for LitematicError {
    fn from(e: NbtError) -> Self {
        LitematicError::Nbt(e)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockState {
    pub name: String,
    pub properties: Vec<(String, String)>,
}

impl BlockState {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), properties: Vec::new() }
    }

    pub fn is_air(&self) -> bool {
        matches!(
            self.name.as_str(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }

    /// Valeur d'une propriété, si présente.
    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Même bloc avec les propriétés triées par nom (forme canonique).
    pub fn normalized(mut self) -> Self {
        self.properties.sort();
        self
    }

    /// Égalité indépendante de l'ordre des propriétés (l'ordre varie selon les fichiers).
    pub fn same_state(&self, other: &BlockState) -> bool {
        self.name == other.name
            && self.properties.len() == other.properties.len()
            && self.clone().normalized().properties == other.clone().normalized().properties
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Metadata {
    pub name: String,
    pub author: String,
    pub description: String,
    pub time_created: i64,
    pub time_modified: i64,
    pub total_volume: i64,
    pub total_blocks: i64,
    pub enclosing_size: [i32; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub name: String,
    /// Position relative à l'origine du placement. Les tailles peuvent être négatives.
    pub position: [i32; 3],
    pub size: [i32; 3],
    pub palette: Vec<BlockState>,
    /// Indices de palette, dans l'ordre y, z, x (x varie le plus vite).
    pub blocks: Vec<u32>,
    pub tile_entities: Vec<Compound>,
    pub entities: Vec<Compound>,
    pub pending_block_ticks: Vec<Tag>,
    pub pending_fluid_ticks: Vec<Tag>,
}

impl Region {
    pub fn abs_size(&self) -> [usize; 3] {
        [
            self.size[0].unsigned_abs() as usize,
            self.size[1].unsigned_abs() as usize,
            self.size[2].unsigned_abs() as usize,
        ]
    }

    pub fn volume(&self) -> usize {
        let [x, y, z] = self.abs_size();
        x * y * z
    }

    fn index(&self, x: usize, y: usize, z: usize) -> Option<usize> {
        let [sx, sy, sz] = self.abs_size();
        if x >= sx || y >= sy || z >= sz {
            return None;
        }
        Some((y * sz + z) * sx + x)
    }

    /// Bloc aux coordonnées locales (0..|taille|) de la région.
    pub fn block(&self, x: usize, y: usize, z: usize) -> Option<&BlockState> {
        let i = self.index(x, y, z)?;
        self.palette.get(*self.blocks.get(i)? as usize)
    }

    pub fn set_block(&mut self, x: usize, y: usize, z: usize, state: BlockState) -> bool {
        let Some(i) = self.index(x, y, z) else { return false };
        let p = match self.palette.iter().position(|s| *s == state) {
            Some(p) => p,
            None => {
                self.palette.push(state);
                self.palette.len() - 1
            }
        };
        self.blocks[i] = p as u32;
        true
    }

    pub fn non_air_count(&self) -> i64 {
        let air: Vec<bool> = self.palette.iter().map(|s| s.is_air()).collect();
        self.blocks.iter().filter(|b| !air.get(**b as usize).copied().unwrap_or(false)).count() as i64
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Litematic {
    pub data_version: i32,
    /// Version du format (6 ou 7 en pratique ; l'écriture produit 6).
    pub version: i32,
    pub metadata: Metadata,
    pub regions: Vec<Region>,
}

/// Nombre de bits par indice de palette.
pub fn bits_for_palette(len: usize) -> u32 {
    let mut bits = 2;
    while (1usize << bits) < len {
        bits += 1;
    }
    bits
}

pub fn unpack_blocks(longs: &[i64], bits: u32, count: usize) -> Result<Vec<u32>, LitematicError> {
    let needed = (count as u128 * bits as u128).div_ceil(64) as usize;
    if longs.len() < needed {
        return Err(LitematicError::Invalid(format!(
            "BlockStates trop court : {} long(s), {} attendu(s)",
            longs.len(),
            needed
        )));
    }
    let mask: u64 = (1u64 << bits) - 1;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let start = i as u64 * bits as u64;
        let li = (start / 64) as usize;
        let off = (start % 64) as u32;
        let mut v = (longs[li] as u64) >> off;
        if off + bits > 64 {
            v |= (longs[li + 1] as u64) << (64 - off);
        }
        out.push((v & mask) as u32);
    }
    Ok(out)
}

pub fn pack_blocks(blocks: &[u32], bits: u32) -> Vec<i64> {
    let n = (blocks.len() as u128 * bits as u128).div_ceil(64) as usize;
    let mut longs = vec![0u64; n];
    let mask: u64 = (1u64 << bits) - 1;
    for (i, b) in blocks.iter().enumerate() {
        let v = *b as u64 & mask;
        let start = i as u64 * bits as u64;
        let li = (start / 64) as usize;
        let off = (start % 64) as u32;
        longs[li] |= v << off;
        if off + bits > 64 {
            longs[li + 1] |= v >> (64 - off);
        }
    }
    longs.into_iter().map(|v| v as i64).collect()
}

fn vec3(c: &Compound, key: &'static str) -> Result<[i32; 3], LitematicError> {
    let v = c.compound(key).ok_or(LitematicError::Missing(key))?;
    Ok([
        v.int("x").ok_or(LitematicError::Missing("x"))?,
        v.int("y").ok_or(LitematicError::Missing("y"))?,
        v.int("z").ok_or(LitematicError::Missing("z"))?,
    ])
}

fn vec3_tag(v: [i32; 3]) -> Tag {
    let mut c = Compound::new();
    c.insert("x", Tag::Int(v[0]));
    c.insert("y", Tag::Int(v[1]));
    c.insert("z", Tag::Int(v[2]));
    Tag::Compound(c)
}

fn compounds(c: &Compound, key: &str) -> Vec<Compound> {
    c.list(key)
        .map(|l| {
            l.iter()
                .filter_map(|t| match t {
                    Tag::Compound(c) => Some(c.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_state(t: &Tag) -> Result<BlockState, LitematicError> {
    let Tag::Compound(c) = t else {
        return Err(LitematicError::Invalid("entrée de palette non compound".into()));
    };
    let name = c.string("Name").ok_or(LitematicError::Missing("Name"))?.to_string();
    let properties = c
        .compound("Properties")
        .map(|p| {
            p.iter()
                .filter_map(|(k, v)| match v {
                    Tag::String(s) => Some((k.clone(), s.clone())),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(BlockState { name, properties })
}

fn parse_region(name: &str, c: &Compound) -> Result<Region, LitematicError> {
    let position = vec3(c, "Position")?;
    let size = vec3(c, "Size")?;
    let palette = c
        .list("BlockStatePalette")
        .ok_or(LitematicError::Missing("BlockStatePalette"))?
        .iter()
        .map(parse_state)
        .collect::<Result<Vec<_>, _>>()?;
    if palette.is_empty() {
        return Err(LitematicError::Invalid("palette vide".into()));
    }
    let longs = c.long_array("BlockStates").ok_or(LitematicError::Missing("BlockStates"))?;
    let mut region = Region {
        name: name.to_string(),
        position,
        size,
        palette,
        blocks: Vec::new(),
        tile_entities: compounds(c, "TileEntities"),
        entities: compounds(c, "Entities"),
        pending_block_ticks: c.list("PendingBlockTicks").map(<[Tag]>::to_vec).unwrap_or_default(),
        pending_fluid_ticks: c.list("PendingFluidTicks").map(<[Tag]>::to_vec).unwrap_or_default(),
    };
    let bits = bits_for_palette(region.palette.len());
    region.blocks = unpack_blocks(longs, bits, region.volume())?;
    if let Some(bad) = region.blocks.iter().find(|b| **b as usize >= region.palette.len()) {
        return Err(LitematicError::Invalid(format!("indice de palette hors limites : {bad}")));
    }
    Ok(region)
}

impl Litematic {
    pub fn from_bytes(gz: &[u8]) -> Result<Self, LitematicError> {
        let mut raw = Vec::new();
        GzDecoder::new(gz).read_to_end(&mut raw)?;
        let (_, root) = nbt::read_root(&raw)?;

        let version = root.int("Version").ok_or(LitematicError::Missing("Version"))?;
        let data_version = root.int("MinecraftDataVersion").unwrap_or(0);
        let m = root.compound("Metadata").ok_or(LitematicError::Missing("Metadata"))?;
        let metadata = Metadata {
            name: m.string("Name").unwrap_or_default().to_string(),
            author: m.string("Author").unwrap_or_default().to_string(),
            description: m.string("Description").unwrap_or_default().to_string(),
            time_created: m.long("TimeCreated").unwrap_or(0),
            time_modified: m.long("TimeModified").unwrap_or(0),
            total_volume: m.long("TotalVolume").unwrap_or(0),
            total_blocks: m.long("TotalBlocks").unwrap_or(0),
            enclosing_size: vec3(m, "EnclosingSize").unwrap_or([0; 3]),
        };
        let regions_tag = root.compound("Regions").ok_or(LitematicError::Missing("Regions"))?;
        let mut regions = Vec::new();
        for (name, tag) in regions_tag.iter() {
            let Tag::Compound(c) = tag else {
                return Err(LitematicError::Invalid(format!("région « {name} » non compound")));
            };
            regions.push(parse_region(name, c)?);
        }
        Ok(Self { data_version, version, metadata, regions })
    }

    pub fn read_file(path: impl AsRef<Path>) -> Result<Self, LitematicError> {
        Self::from_bytes(&std::fs::read(path)?)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, LitematicError> {
        let mut regions = Compound::new();
        let (mut volume, mut blocks) = (0i64, 0i64);
        for r in &self.regions {
            volume += r.volume() as i64;
            blocks += r.non_air_count();

            let mut c = Compound::new();
            c.insert("Position", vec3_tag(r.position));
            c.insert("Size", vec3_tag(r.size));
            let palette = r
                .palette
                .iter()
                .map(|s| {
                    let mut e = Compound::new();
                    e.insert("Name", Tag::String(s.name.clone()));
                    if !s.properties.is_empty() {
                        let mut p = Compound::new();
                        for (k, v) in &s.properties {
                            p.insert(k, Tag::String(v.clone()));
                        }
                        e.insert("Properties", Tag::Compound(p));
                    }
                    Tag::Compound(e)
                })
                .collect();
            c.insert("BlockStatePalette", Tag::List(10, palette));
            c.insert(
                "BlockStates",
                Tag::LongArray(pack_blocks(&r.blocks, bits_for_palette(r.palette.len()))),
            );
            c.insert(
                "TileEntities",
                Tag::List(10, r.tile_entities.iter().cloned().map(Tag::Compound).collect()),
            );
            c.insert(
                "Entities",
                Tag::List(10, r.entities.iter().cloned().map(Tag::Compound).collect()),
            );
            c.insert("PendingBlockTicks", Tag::List(10, r.pending_block_ticks.clone()));
            c.insert("PendingFluidTicks", Tag::List(10, r.pending_fluid_ticks.clone()));
            regions.insert(&r.name, Tag::Compound(c));
        }

        let mut meta = Compound::new();
        meta.insert("Name", Tag::String(self.metadata.name.clone()));
        meta.insert("Author", Tag::String(self.metadata.author.clone()));
        meta.insert("Description", Tag::String(self.metadata.description.clone()));
        meta.insert("TimeCreated", Tag::Long(self.metadata.time_created));
        meta.insert("TimeModified", Tag::Long(self.metadata.time_modified));
        meta.insert("EnclosingSize", vec3_tag(self.metadata.enclosing_size));
        meta.insert("RegionCount", Tag::Int(self.regions.len() as i32));
        meta.insert("TotalVolume", Tag::Long(volume));
        meta.insert("TotalBlocks", Tag::Long(blocks));

        let mut root = Compound::new();
        root.insert("MinecraftDataVersion", Tag::Int(self.data_version));
        root.insert("Version", Tag::Int(self.version));
        root.insert("Metadata", Tag::Compound(meta));
        root.insert("Regions", Tag::Compound(regions));

        let raw = nbt::write_root("", &root);
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw)?;
        Ok(enc.finish()?)
    }

    pub fn write_file(&self, path: impl AsRef<Path>) -> Result<(), LitematicError> {
        std::fs::write(path, self.to_bytes()?)?;
        Ok(())
    }
}
