//! Noyau de Litematica pour Sunrise : format de fichier, indépendant de l'API de mods.

pub mod formats;
pub mod config;
pub mod ghost;
pub mod litematic;
pub mod materials;
pub mod nbt;
pub mod overlay;
pub mod paste;
pub mod placement;
pub mod position;
pub mod selection;
pub mod transform;
pub mod verifier;

pub use litematic::{BlockState, Litematic, LitematicError, Metadata, Region};
pub use placement::{
    BasePlacement, EnabledCondition, PlacedSchematic, SchematicPlacement, SubRegionPlacement,
};
pub use position::{IntBox, Pos};
pub use transform::{Mirror, Rotation, Transform};

#[cfg(test)]
mod tests {
    use super::litematic::{bits_for_palette, pack_blocks, unpack_blocks};
    use super::*;

    #[test]
    fn bits_follow_litematica_rule() {
        assert_eq!(bits_for_palette(1), 2);
        assert_eq!(bits_for_palette(4), 2);
        assert_eq!(bits_for_palette(5), 3);
        assert_eq!(bits_for_palette(17), 5);
        assert_eq!(bits_for_palette(1025), 11);
    }

    #[test]
    fn pack_unpack_roundtrip_across_long_boundaries() {
        for palette_len in [1usize, 3, 5, 17, 300] {
            let bits = bits_for_palette(palette_len);
            let blocks: Vec<u32> = (0..1000).map(|i| (i * 7 % palette_len) as u32).collect();
            let packed = pack_blocks(&blocks, bits);
            assert_eq!(packed.len(), (blocks.len() * bits as usize).div_ceil(64));
            assert_eq!(unpack_blocks(&packed, bits, blocks.len()).unwrap(), blocks);
        }
    }

    #[test]
    fn unpack_rejects_short_array() {
        assert!(unpack_blocks(&[0], 5, 100).is_err());
    }

    #[test]
    fn file_roundtrip_with_negative_size() {
        let mut region = Region {
            name: "main".into(),
            position: [1, 2, 3],
            size: [-3, 2, 4],
            palette: vec![BlockState::new("minecraft:air")],
            blocks: vec![0; 24],
            tile_entities: vec![],
            entities: vec![],
            pending_block_ticks: vec![],
            pending_fluid_ticks: vec![],
        };
        let mut stone = BlockState::new("minecraft:oak_stairs");
        stone.properties.push(("facing".into(), "north".into()));
        assert!(region.set_block(2, 1, 3, stone.clone()));
        assert!(region.set_block(0, 0, 0, BlockState::new("minecraft:stone")));
        assert!(!region.set_block(3, 0, 0, BlockState::new("minecraft:stone")));

        let lit = Litematic {
            data_version: 3955,
            version: 6,
            metadata: Metadata {
                name: "test".into(),
                author: "moi".into(),
                description: String::new(),
                time_created: 1,
                time_modified: 2,
                total_volume: 0,
                total_blocks: 0,
                enclosing_size: [3, 2, 4],
            },
            regions: vec![region],
        };
        let back = Litematic::from_bytes(&lit.to_bytes().unwrap()).unwrap();
        assert_eq!(back.regions[0].block(2, 1, 3), Some(&stone));
        assert_eq!(back.regions[0].block(0, 0, 0).unwrap().name, "minecraft:stone");
        assert_eq!(back.regions[0].size, [-3, 2, 4]);
        assert_eq!(back.metadata.total_volume, 24);
        assert_eq!(back.metadata.total_blocks, 2);
        assert_eq!(back.regions, lit.regions);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(Litematic::from_bytes(b"pas du gzip").is_err());
    }
}
