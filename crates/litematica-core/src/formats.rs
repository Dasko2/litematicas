//! Autres formats de schéma : structure vanilla (`.nbt`) et Sponge (`.schem`, versions 2 et 3).
//! Tous sont convertis vers un `Litematic` à une seule région, comme le fait Litematica
//! (`SchematicType` : `LITEMATICA`, `VANILLA`, `SPONGE`, `SCHEMATICA`).

use std::io::Read;

use flate2::read::GzDecoder;

use crate::litematic::{BlockState, Litematic, LitematicError, Metadata, Region};
use crate::nbt::{self, Compound, Tag};

const AIR: &str = "minecraft:air";

/// Lit `nom[a=b,c=d]` (clé de palette Sponge).
pub fn parse_state_string(s: &str) -> BlockState {
    match s.split_once('[') {
        None => BlockState::new(s),
        Some((name, rest)) => {
            let mut st = BlockState::new(name);
            for kv in rest.trim_end_matches(']').split(',').filter(|p| !p.is_empty()) {
                if let Some((k, v)) = kv.split_once('=') {
                    st.properties.push((k.to_string(), v.to_string()));
                }
            }
            st.properties.sort();
            st
        }
    }
}

fn gunzip_if_needed(bytes: &[u8]) -> Result<Vec<u8>, LitematicError> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut raw = Vec::new();
        GzDecoder::new(bytes).read_to_end(&mut raw)?;
        Ok(raw)
    } else {
        Ok(bytes.to_vec())
    }
}

fn ints(c: &Compound, key: &'static str) -> Result<Vec<i32>, LitematicError> {
    match c.get(key) {
        Some(Tag::List(_, v)) => Ok(v
            .iter()
            .filter_map(|t| if let Tag::Int(i) = t { Some(*i) } else { None })
            .collect()),
        Some(Tag::IntArray(v)) => Ok(v.clone()),
        _ => Err(LitematicError::Missing(key)),
    }
}

fn finish(name: &str, data_version: i32, mut region: Region) -> Litematic {
    region.name = name.to_string();
    let [sx, sy, sz] = region.size;
    let non_air = region
        .blocks
        .iter()
        .filter(|i| region.palette[**i as usize].name != AIR)
        .count() as i64;
    Litematic {
        data_version,
        version: 6,
        metadata: Metadata {
            name: name.to_string(),
            total_volume: region.volume() as i64,
            total_blocks: non_air,
            enclosing_size: [sx, sy, sz],
            ..Metadata::default()
        },
        regions: vec![region],
    }
}

fn empty_region(size: [i32; 3]) -> Region {
    Region {
        name: String::new(),
        position: [0; 3],
        size,
        palette: vec![BlockState::new(AIR)],
        blocks: Vec::new(),
        tile_entities: Vec::new(),
        entities: Vec::new(),
        pending_block_ticks: Vec::new(),
        pending_fluid_ticks: Vec::new(),
    }
}

/// Structure vanilla : `size`, `palette`, `blocks[{state,pos,nbt}]`. Les positions absentes sont de l'air.
pub fn from_vanilla_nbt(name: &str, bytes: &[u8]) -> Result<Litematic, LitematicError> {
    let (_, root) = nbt::read_root(&gunzip_if_needed(bytes)?)?;
    let size = ints(&root, "size")?;
    if size.len() != 3 || size.iter().any(|s| *s <= 0) {
        return Err(LitematicError::Invalid("size invalide".into()));
    }
    let mut region = empty_region([size[0], size[1], size[2]]);
    let palette_tags = root.list("palette").ok_or(LitematicError::Missing("palette"))?;
    for t in palette_tags {
        let Tag::Compound(c) = t else { return Err(LitematicError::Invalid("palette".into())) };
        let mut st = BlockState::new(c.string("Name").ok_or(LitematicError::Missing("Name"))?);
        if let Some(p) = c.compound("Properties") {
            for (k, v) in p.iter() {
                if let Tag::String(v) = v {
                    st.properties.push((k.clone(), v.clone()));
                }
            }
            st.properties.sort();
        }
        region.palette.push(st); // décalé de 1 : l'indice 0 est l'air
    }
    let vol = region.volume();
    region.blocks = vec![0; vol];
    let [sx, sy, sz] = region.abs_size();
    for t in root.list("blocks").ok_or(LitematicError::Missing("blocks"))? {
        let Tag::Compound(b) = t else { continue };
        let state = b.int("state").ok_or(LitematicError::Missing("state"))?;
        let pos = ints(b, "pos")?;
        if pos.len() != 3 || state < 0 || state as usize >= palette_tags.len() {
            return Err(LitematicError::Invalid("bloc invalide".into()));
        }
        let (x, y, z) = (pos[0], pos[1], pos[2]);
        if x < 0 || y < 0 || z < 0 || x as usize >= sx || y as usize >= sy || z as usize >= sz {
            return Err(LitematicError::Invalid(format!("position hors structure : {pos:?}")));
        }
        region.blocks[(y as usize * sz + z as usize) * sx + x as usize] = state as u32 + 1;
        if let Some(Tag::Compound(nbt)) = b.get("nbt") {
            let mut te = nbt.clone();
            te.insert("x", Tag::Int(x));
            te.insert("y", Tag::Int(y));
            te.insert("z", Tag::Int(z));
            region.tile_entities.push(te);
        }
    }
    let dv = root.int("DataVersion").unwrap_or(0);
    Ok(finish(name, dv, region))
}

fn varints(data: &[i8], count: usize) -> Result<Vec<u32>, LitematicError> {
    let mut out = Vec::with_capacity(count);
    let (mut value, mut shift) = (0u32, 0u32);
    for b in data {
        let b = *b as u8;
        value |= u32::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            out.push(value);
            (value, shift) = (0, 0);
        } else {
            shift += 7;
            if shift > 28 {
                return Err(LitematicError::Invalid("varint trop long".into()));
            }
        }
    }
    if out.len() != count {
        return Err(LitematicError::Invalid(format!("BlockData : {} entrées au lieu de {count}", out.len())));
    }
    Ok(out)
}

/// Sponge v2 (champs à la racine) ou v3 (tout sous `Schematic`, blocs sous `Blocks`).
pub fn from_sponge(name: &str, bytes: &[u8]) -> Result<Litematic, LitematicError> {
    let (_, root) = nbt::read_root(&gunzip_if_needed(bytes)?)?;
    let (schem, v3) = match root.compound("Schematic") {
        Some(s) => (s, true),
        None => (&root, false),
    };
    let dim = |k: &'static str| -> Result<i32, LitematicError> {
        schem.int(k).filter(|v| *v > 0).ok_or(LitematicError::Missing(k))
    };
    let (w, h, l) = (dim("Width")?, dim("Height")?, dim("Length")?);
    let blocks = if v3 { schem.compound("Blocks").ok_or(LitematicError::Missing("Blocks"))? } else { schem };
    let pal = blocks.compound("Palette").ok_or(LitematicError::Missing("Palette"))?;
    let mut region = empty_region([w, h, l]);
    region.palette.clear();
    let mut by_id: Vec<(i32, BlockState)> = Vec::new();
    for (k, v) in pal.iter() {
        if let Tag::Int(id) = v {
            by_id.push((*id, parse_state_string(k)));
        }
    }
    by_id.sort_by_key(|(id, _)| *id);
    for (expected, (id, st)) in by_id.into_iter().enumerate() {
        if id != expected as i32 {
            return Err(LitematicError::Invalid("indices de palette non contigus".into()));
        }
        region.palette.push(st);
    }
    let data_key = if v3 { "Data" } else { "BlockData" };
    let Some(Tag::ByteArray(data)) = blocks.get(data_key) else {
        return Err(LitematicError::Missing("BlockData"));
    };
    region.blocks = varints(data, region.volume())?;
    if let Some(bad) = region.blocks.iter().find(|i| **i as usize >= region.palette.len()) {
        return Err(LitematicError::Invalid(format!("indice de palette hors limites : {bad}")));
    }
    let be_key = if v3 { "BlockEntities" } else { "BlockEntities" };
    for t in blocks.list(be_key).unwrap_or_default() {
        let Tag::Compound(c) = t else { continue };
        let Ok(pos) = ints(c, "Pos") else { continue };
        if pos.len() != 3 {
            continue;
        }
        let mut te = Compound::new();
        if let Some(id) = c.string("Id") {
            te.insert("id", Tag::String(id.to_string()));
        }
        let extra = if v3 { c.compound("Data") } else { Some(c) };
        if let Some(extra) = extra {
            for (k, v) in extra.iter() {
                if !matches!(k.as_str(), "Pos" | "Id") {
                    te.insert(k, v.clone());
                }
            }
        }
        te.insert("x", Tag::Int(pos[0]));
        te.insert("y", Tag::Int(pos[1]));
        te.insert("z", Tag::Int(pos[2]));
        region.tile_entities.push(te);
    }
    Ok(finish(name, schem.int("DataVersion").unwrap_or(0), region))
}

/// Format reconnu d'après l'extension, avec repli sur le contenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchematicFormat {
    Litematic,
    Vanilla,
    Sponge,
}

impl SchematicFormat {
    pub fn from_extension(file_name: &str) -> Option<Self> {
        let lower = file_name.to_ascii_lowercase();
        if lower.ends_with(".litematic") {
            Some(Self::Litematic)
        } else if lower.ends_with(".schem") {
            Some(Self::Sponge)
        } else if lower.ends_with(".nbt") {
            Some(Self::Vanilla)
        } else {
            None
        }
    }
}

/// Lit un schéma de n'importe quel format pris en charge d'après le nom du fichier.
pub fn read_any(file_name: &str, bytes: &[u8]) -> Result<Litematic, LitematicError> {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    match SchematicFormat::from_extension(file_name) {
        Some(SchematicFormat::Litematic) => Litematic::from_bytes(bytes),
        Some(SchematicFormat::Sponge) => from_sponge(stem, bytes),
        Some(SchematicFormat::Vanilla) => from_vanilla_nbt(stem, bytes),
        None => Err(LitematicError::Invalid(format!("extension non prise en charge : {file_name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comp(entries: Vec<(&str, Tag)>) -> Compound {
        let mut c = Compound::new();
        for (k, v) in entries {
            c.insert(k, v);
        }
        c
    }

    fn int_list(v: &[i32]) -> Tag {
        Tag::List(3, v.iter().map(|i| Tag::Int(*i)).collect())
    }

    #[test]
    fn state_strings() {
        let s = parse_state_string("minecraft:oak_stairs[half=bottom,facing=east]");
        assert_eq!(s.name, "minecraft:oak_stairs");
        assert_eq!(s.property("facing"), Some("east"));
        assert_eq!(parse_state_string("minecraft:stone").properties.len(), 0);
    }

    #[test]
    fn vanilla_structure_fills_missing_positions_with_air() {
        let root = comp(vec![
            ("DataVersion", Tag::Int(4000)),
            ("size", int_list(&[2, 1, 2])),
            (
                "palette",
                Tag::List(10, vec![
                    Tag::Compound(comp(vec![("Name", Tag::String("minecraft:stone".into()))])),
                    Tag::Compound(comp(vec![
                        ("Name", Tag::String("minecraft:chest".into())),
                        ("Properties", Tag::Compound(comp(vec![("facing", Tag::String("north".into()))]))),
                    ])),
                ]),
            ),
            (
                "blocks",
                Tag::List(10, vec![
                    Tag::Compound(comp(vec![("state", Tag::Int(0)), ("pos", int_list(&[0, 0, 0]))])),
                    Tag::Compound(comp(vec![
                        ("state", Tag::Int(1)),
                        ("pos", int_list(&[1, 0, 1])),
                        ("nbt", Tag::Compound(comp(vec![("id", Tag::String("minecraft:chest".into()))]))),
                    ])),
                ]),
            ),
        ]);
        let l = from_vanilla_nbt("tour", &nbt::write_root("", &root)).unwrap();
        let r = &l.regions[0];
        assert_eq!(r.size, [2, 1, 2]);
        assert_eq!(r.block(0, 0, 0).unwrap().name, "minecraft:stone");
        assert_eq!(r.block(1, 0, 0).unwrap().name, AIR);
        let chest = r.block(1, 0, 1).unwrap();
        assert_eq!(chest.property("facing"), Some("north"));
        assert_eq!(l.metadata.total_blocks, 2);
        assert_eq!(l.data_version, 4000);
        assert_eq!(r.tile_entities.len(), 1);
        assert_eq!(r.tile_entities[0].int("z"), Some(1));
    }

    #[test]
    fn vanilla_rejects_out_of_range_blocks() {
        let root = comp(vec![
            ("size", int_list(&[1, 1, 1])),
            ("palette", Tag::List(10, vec![Tag::Compound(comp(vec![("Name", Tag::String("minecraft:stone".into()))]))])),
            ("blocks", Tag::List(10, vec![Tag::Compound(comp(vec![("state", Tag::Int(0)), ("pos", int_list(&[3, 0, 0]))]))])),
        ]);
        assert!(from_vanilla_nbt("x", &nbt::write_root("", &root)).is_err());
    }

    fn sponge_blocks(extra_root: bool) -> Vec<u8> {
        let pal = comp(vec![
            ("minecraft:air", Tag::Int(0)),
            ("minecraft:stone", Tag::Int(1)),
            ("minecraft:oak_stairs[facing=east,half=bottom]", Tag::Int(2)),
        ]);
        // 2x1x2, ordre x + z*W + y*W*L : stone, air, stairs(id 2), stone ; 200 > 127 testé ailleurs
        let data = Tag::ByteArray(vec![1, 0, 2, 1]);
        if extra_root {
            // v3
            let blocks = comp(vec![("Palette", Tag::Compound(pal)), ("Data", data)]);
            let schem = comp(vec![
                ("Version", Tag::Int(3)),
                ("DataVersion", Tag::Int(4100)),
                ("Width", Tag::Short(2)),
                ("Height", Tag::Short(1)),
                ("Length", Tag::Short(2)),
                ("Blocks", Tag::Compound(blocks)),
            ]);
            nbt::write_root("Schematic", &comp(vec![("Schematic", Tag::Compound(schem))]))
        } else {
            let root = comp(vec![
                ("Version", Tag::Int(2)),
                ("DataVersion", Tag::Int(3700)),
                ("Width", Tag::Short(2)),
                ("Height", Tag::Short(1)),
                ("Length", Tag::Short(2)),
                ("Palette", Tag::Compound(pal)),
                ("BlockData", data),
            ]);
            nbt::write_root("Schematic", &root)
        }
    }

    #[test]
    fn sponge_v2_and_v3_agree() {
        let a = from_sponge("a", &sponge_blocks(false)).unwrap();
        let b = from_sponge("a", &sponge_blocks(true)).unwrap();
        for l in [&a, &b] {
            let r = &l.regions[0];
            assert_eq!(r.block(0, 0, 0).unwrap().name, "minecraft:stone");
            assert_eq!(r.block(1, 0, 0).unwrap().name, AIR);
            assert_eq!(r.block(0, 0, 1).unwrap().property("facing"), Some("east"));
            assert_eq!(r.block(1, 0, 1).unwrap().name, "minecraft:stone");
            assert_eq!(l.metadata.total_blocks, 3);
        }
        assert_eq!(a.data_version, 3700);
        assert_eq!(b.data_version, 4100);
    }

    #[test]
    fn multibyte_varints() {
        // 200 = 0xC8 0x01
        assert_eq!(varints(&[-56, 1, 5], 2).unwrap(), vec![200, 5]);
        assert!(varints(&[-56], 1).is_err());
        assert!(varints(&[1, 1], 1).is_err());
    }

    #[test]
    fn dispatch_by_extension() {
        assert_eq!(SchematicFormat::from_extension("A.SCHEM"), Some(SchematicFormat::Sponge));
        assert_eq!(SchematicFormat::from_extension("a.nbt"), Some(SchematicFormat::Vanilla));
        assert!(read_any("a.txt", &[]).is_err());
        assert!(read_any("a.schem", &sponge_blocks(false)).is_ok());
    }
}
