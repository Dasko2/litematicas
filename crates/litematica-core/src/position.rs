//! Port des fonctions de géométrie de `litematica.util.PositionUtils` utilisées par les placements.

pub type Pos = [i32; 3];

/// Boîte alignée sur les axes, bornes incluses (`IntBoundingBox`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntBox {
    pub min: Pos,
    pub max: Pos,
}

impl IntBox {
    /// Boîte définie par deux coins quelconques.
    pub fn from_corners(a: Pos, b: Pos) -> Self {
        Self {
            min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
            max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
        }
    }

    pub fn contains(&self, p: Pos) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }

    /// Taille en blocs (`getAreaSizeFromBox`).
    pub fn size(&self) -> Pos {
        [
            self.max[0] - self.min[0] + 1,
            self.max[1] - self.min[1] + 1,
            self.max[2] - self.min[2] + 1,
        ]
    }

    pub fn volume(&self) -> i64 {
        let s = self.size();
        s[0] as i64 * s[1] as i64 * s[2] as i64
    }

    pub fn positions(&self) -> impl Iterator<Item = Pos> + '_ {
        let (min, max) = (self.min, self.max);
        (min[1]..=max[1]).flat_map(move |y| {
            (min[2]..=max[2]).flat_map(move |z| (min[0]..=max[0]).map(move |x| [x, y, z]))
        })
    }
}

pub fn add(a: Pos, b: Pos) -> Pos {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Pos, b: Pos) -> Pos {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `getRelativeEndPositionFromAreaSize` : décalage du dernier bloc par rapport au premier.
/// Une taille négative s'étend dans le sens négatif.
pub fn relative_end_from_size(size: Pos) -> Pos {
    let f = |v: i32| if v >= 0 { v - 1 } else { v + 1 };
    [f(size[0]), f(size[1]), f(size[2])]
}

/// `getAreaSize` : taille signée entre deux coins (négative si corner2 est avant corner1).
pub fn area_size(corner1: Pos, corner2: Pos) -> Pos {
    let f = |a: i32, b: i32| {
        let d = b - a;
        if d >= 0 {
            d + 1
        } else {
            d - 1
        }
    };
    [f(corner1[0], corner2[0]), f(corner1[1], corner2[1]), f(corner1[2], corner2[2])]
}

pub fn absolute_size(size: Pos) -> Pos {
    [size[0].abs(), size[1].abs(), size[2].abs()]
}

pub fn area_volume(size: Pos) -> i64 {
    size[0].abs() as i64 * size[1].abs() as i64 * size[2].abs() as i64
}

/// `getEnclosingBox` : plus petite boîte contenant toutes les boîtes données.
pub fn enclosing_box(boxes: impl IntoIterator<Item = IntBox>) -> Option<IntBox> {
    boxes.into_iter().reduce(|a, b| IntBox {
        min: [a.min[0].min(b.min[0]), a.min[1].min(b.min[1]), a.min[2].min(b.min[2])],
        max: [a.max[0].max(b.max[0]), a.max[1].max(b.max[1]), a.max[2].max(b.max[2])],
    })
}

/// Position d'un chunk (16×16 blocs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    pub fn of_block(p: Pos) -> Self {
        Self { x: p[0] >> 4, z: p[2] >> 4 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// Tranche du monde visible/traitée, bornes incluses (couches de rendu de Litematica).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerRange {
    pub axis: Axis,
    pub min: i32,
    pub max: i32,
}

/// `getPerChunkBoxes` / `getLayerRangeClampedPerChunkBoxes` : découpe chaque boîte par chunk
/// (rangée Z en premier, puis X). Avec une plage de couches, les boîtes sont d'abord rognées ;
/// celles qui n'y touchent pas sont écartées. Les boîtes qui se recouvrent ne sont pas fusionnées.
pub fn per_chunk_boxes(boxes: &[IntBox], range: Option<LayerRange>) -> Vec<(ChunkPos, IntBox)> {
    let mut out = Vec::new();
    for b in boxes {
        let (mut min, mut max) = (b.min, b.max);
        if let Some(r) = range {
            let i = match r.axis {
                Axis::X => 0,
                Axis::Y => 1,
                Axis::Z => 2,
            };
            if r.max < min[i] || r.min > max[i] {
                continue;
            }
            min[i] = min[i].max(r.min);
            max[i] = max[i].min(r.max);
        }
        for cz in (min[2] >> 4)..=(max[2] >> 4) {
            for cx in (min[0] >> 4)..=(max[0] >> 4) {
                let (cmin_x, cmin_z) = (cx << 4, cz << 4);
                out.push((
                    ChunkPos::new(cx, cz),
                    IntBox {
                        min: [min[0].max(cmin_x), min[1], min[2].max(cmin_z)],
                        max: [max[0].min(cmin_x + 15), max[1], max[2].min(cmin_z + 15)],
                    },
                ));
            }
        }
    }
    out
}

/// Axes d'une position, dans l'ordre des bits du masque de verrouillage (`Coordinate`).
pub const COORD_X: u8 = 0b001;
pub const COORD_Y: u8 = 0b010;
pub const COORD_Z: u8 = 0b100;

/// `getModifiedPartiallyLockedPosition` : les coordonnées verrouillées gardent leur ancienne valeur.
pub fn partially_locked_position(original: Pos, new: Pos, lock_mask: u8) -> Pos {
    let mut p = new;
    for (i, bit) in [COORD_X, COORD_Y, COORD_Z].into_iter().enumerate() {
        if lock_mask & bit != 0 {
            p[i] = original[i];
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_position_follows_the_sign_of_the_size() {
        assert_eq!(relative_end_from_size([3, 2, -4]), [2, 1, -3]);
    }

    #[test]
    fn area_size_is_signed_and_inclusive() {
        assert_eq!(area_size([0, 0, 0], [2, 0, -3]), [3, 1, -4]);
        assert_eq!(area_size([5, 5, 5], [5, 5, 5]), [1, 1, 1]);
    }

    #[test]
    fn enclosing_box_covers_all() {
        let a = IntBox::from_corners([0, 0, 0], [2, 2, 2]);
        let b = IntBox::from_corners([5, -1, 1], [4, 0, 3]);
        let e = enclosing_box([a, b]).unwrap();
        assert_eq!(e, IntBox { min: [0, -1, 0], max: [5, 2, 3] });
        assert_eq!(enclosing_box([]), None);
    }

    #[test]
    fn locked_coordinates_keep_their_old_value() {
        assert_eq!(partially_locked_position([1, 2, 3], [9, 9, 9], COORD_Y), [9, 2, 9]);
        assert_eq!(partially_locked_position([1, 2, 3], [9, 9, 9], 0), [9, 9, 9]);
        assert_eq!(partially_locked_position([1, 2, 3], [9, 9, 9], COORD_X | COORD_Z), [1, 9, 3]);
    }

    #[test]
    fn boxes_are_split_per_chunk_with_negative_coordinates() {
        let b = IntBox { min: [-3, 5, 14], max: [2, 9, 17] };
        let v = per_chunk_boxes(&[b], None);
        let chunks: Vec<_> = v.iter().map(|(c, _)| (c.x, c.z)).collect();
        // rangée z=0 d'abord (x=-1 puis 0), puis z=1
        assert_eq!(chunks, vec![(-1, 0), (0, 0), (-1, 1), (0, 1)]);
        assert_eq!(v[0].1, IntBox { min: [-3, 5, 14], max: [-1, 9, 15] });
        assert_eq!(v[3].1, IntBox { min: [0, 5, 16], max: [2, 9, 17] });
        let total: i64 = v.iter().map(|(_, b)| b.volume()).sum();
        assert_eq!(total, b.volume());
    }

    #[test]
    fn layer_range_clamps_and_drops_boxes() {
        let b = IntBox { min: [0, 0, 0], max: [3, 10, 3] };
        let r = LayerRange { axis: Axis::Y, min: 4, max: 6 };
        let v = per_chunk_boxes(&[b], Some(r));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].1, IntBox { min: [0, 4, 0], max: [3, 6, 3] });
        let none = LayerRange { axis: Axis::Y, min: 20, max: 30 };
        assert!(per_chunk_boxes(&[b], Some(none)).is_empty());
    }

    #[test]
    fn box_iteration_is_y_z_x_ordered() {
        let b = IntBox::from_corners([0, 0, 0], [1, 0, 1]);
        let v: Vec<_> = b.positions().collect();
        assert_eq!(v, vec![[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1]]);
        assert_eq!(b.volume(), 4);
    }
}
