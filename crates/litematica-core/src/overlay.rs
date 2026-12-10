//! Géométrie des surcouches (contours de boîtes), indépendante de l'API de rendu.
//! Équivalent du calcul fait par `RenderUtils.renderAreaOutline` / `drawBoxAllEdgesBatchedLines`.

use crate::position::IntBox;

/// Un segment en coordonnées monde (coins de blocs, donc bornes max + 1).
pub type Segment = ([f64; 3], [f64; 3]);

/// Les 12 arêtes de la boîte. `expand` agrandit légèrement la boîte de chaque côté
/// (le Java décale de 0,001 bloc pour éviter le z-fighting avec les faces des blocs).
pub fn box_edges(b: &IntBox, expand: f64) -> [Segment; 12] {
    let lo = [
        b.min[0] as f64 - expand,
        b.min[1] as f64 - expand,
        b.min[2] as f64 - expand,
    ];
    let hi = [
        b.max[0] as f64 + 1.0 + expand,
        b.max[1] as f64 + 1.0 + expand,
        b.max[2] as f64 + 1.0 + expand,
    ];
    let c = |x: usize, y: usize, z: usize| {
        [
            if x == 0 { lo[0] } else { hi[0] },
            if y == 0 { lo[1] } else { hi[1] },
            if z == 0 { lo[2] } else { hi[2] },
        ]
    };
    let mut out = [([0.0; 3], [0.0; 3]); 12];
    let mut i = 0;
    for a in 0..2 {
        for b2 in 0..2 {
            out[i] = (c(0, a, b2), c(1, a, b2)); // arêtes parallèles à X
            out[i + 1] = (c(a, 0, b2), c(a, 1, b2)); // parallèles à Y
            out[i + 2] = (c(a, b2, 0), c(a, b2, 1)); // parallèles à Z
            i += 3;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_block_box_has_twelve_unit_edges() {
        let edges = box_edges(&IntBox { min: [2, 3, 4], max: [2, 3, 4] }, 0.0);
        assert_eq!(edges.len(), 12);
        for (a, b) in edges {
            let d: Vec<f64> = (0..3).map(|i| (b[i] - a[i]).abs()).collect();
            assert_eq!(d.iter().filter(|v| **v == 1.0).count(), 1);
            assert_eq!(d.iter().filter(|v| **v == 0.0).count(), 2);
            for i in 0..3 {
                let base = [2.0, 3.0, 4.0][i];
                assert!(a[i] >= base && a[i] <= base + 1.0);
            }
        }
    }

    #[test]
    fn edges_are_distinct_and_span_the_box() {
        let b = IntBox { min: [0, 0, 0], max: [3, 1, 2] };
        let edges = box_edges(&b, 0.0);
        let mut seen = std::collections::HashSet::new();
        for (a, c) in edges {
            let key = |p: [f64; 3]| (p[0] as i64, p[1] as i64, p[2] as i64);
            let (k1, k2) = (key(a), key(c));
            assert!(seen.insert(if k1 < k2 { (k1, k2) } else { (k2, k1) }));
            for p in [a, c] {
                assert!((0.0..=4.0).contains(&p[0]));
                assert!((0.0..=2.0).contains(&p[1]));
                assert!((0.0..=3.0).contains(&p[2]));
            }
        }
        assert_eq!(seen.len(), 12);
    }

    #[test]
    fn expand_grows_each_side() {
        let edges = box_edges(&IntBox { min: [0; 3], max: [0; 3] }, 0.001);
        let xs: Vec<f64> = edges.iter().flat_map(|(a, b)| [a[0], b[0]]).collect();
        assert!(xs.iter().any(|v| (*v + 0.001).abs() < 1e-9));
        assert!(xs.iter().any(|v| (*v - 1.001).abs() < 1e-9));
    }
}
