//! Préparation du rendu fantôme : regroupe les blocs d'un placement par modèle.
//! Le rendu lui-même (instances de modèles) est fait par le mod ; ici tout est testable sans le jeu.

use crate::litematic::BlockState;
use crate::placement::PlacedSchematic;
use crate::position::Pos;

/// Une série de positions à dessiner avec le même modèle `M` (un `ModelRef` côté Sunrise).
#[derive(Debug, Clone, PartialEq)]
pub struct GhostBatch<M> {
    pub model: M,
    pub positions: Vec<Pos>,
}

fn is_air(state: &BlockState) -> bool {
    matches!(state.name.as_str(), "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
}

/// Regroupe les blocs par état de palette. `resolve` renvoie le modèle d'un état, ou `None` si
/// l'état n'a rien à dessiner (bloc inconnu du jeu, modèle absent) : ses blocs sont alors ignorés.
/// `resolve` n'est appelé qu'une fois par état distinct. L'ordre des lots suit la palette et les
/// positions sont triées (y, z, x), pour un résultat stable.
pub fn build_batches<M: Copy>(
    placed: &PlacedSchematic,
    mut resolve: impl FnMut(&BlockState) -> Option<M>,
) -> Vec<GhostBatch<M>> {
    let models: Vec<Option<M>> = placed
        .palette
        .iter()
        .map(|s| if is_air(s) { None } else { resolve(s) })
        .collect();
    let mut buckets: Vec<Vec<Pos>> = vec![Vec::new(); placed.palette.len()];
    for (pos, idx) in &placed.blocks {
        if models.get(*idx as usize).copied().flatten().is_some() {
            buckets[*idx as usize].push(*pos);
        }
    }
    models
        .into_iter()
        .zip(buckets)
        .filter_map(|(m, mut positions)| {
            let model = m?;
            if positions.is_empty() {
                return None;
            }
            positions.sort_by_key(|p| (p[1], p[2], p[0]));
            Some(GhostBatch { model, positions })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn placed() -> PlacedSchematic {
        let mut blocks = HashMap::new();
        blocks.insert([1, 0, 0], 0);
        blocks.insert([0, 0, 0], 0);
        blocks.insert([0, 1, 0], 1);
        blocks.insert([5, 5, 5], 2);
        PlacedSchematic {
            palette: vec![
                BlockState::new("minecraft:stone"),
                BlockState::new("minecraft:glass"),
                BlockState::new("minecraft:air"),
            ],
            blocks,
            ..Default::default()
        }
    }

    #[test]
    fn groups_sorts_and_skips_air() {
        let batches = build_batches(&placed(), |s| Some(s.name.len() as u32));
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].positions, vec![[0, 0, 0], [1, 0, 0]]);
        assert_eq!(batches[1].positions, vec![[0, 1, 0]]);
    }

    #[test]
    fn unresolved_states_are_dropped_and_resolved_once() {
        let mut calls = 0;
        let batches = build_batches(&placed(), |s| {
            calls += 1;
            (s.name == "minecraft:stone").then_some(7u8)
        });
        assert_eq!(calls, 2); // l'air n'est pas demandé
        assert_eq!(batches, vec![GhostBatch { model: 7, positions: vec![[0, 0, 0], [1, 0, 0]] }]);
    }
}
