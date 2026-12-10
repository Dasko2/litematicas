//! Collage par commandes (`/setblock`, `/fill`), comme le mode « commandes » de Litematica
//! pour les serveurs distants : le serveur vérifie les permissions (opérateur requis).

use std::collections::VecDeque;

use crate::litematic::BlockState;
use crate::placement::PlacedSchematic;
use crate::position::Pos;

/// `minecraft:oak_stairs[facing=east,half=bottom]`.
pub fn state_to_command_string(state: &BlockState) -> String {
    let s = state.clone().normalized();
    if s.properties.is_empty() {
        return s.name;
    }
    let props: Vec<String> = s.properties.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{}[{}]", s.name, props.join(","))
}

/// Un nom de bloc ou une propriété ne doit contenir ni espace ni saut de ligne ni `/` :
/// un schéma malveillant pourrait sinon injecter une autre commande.
fn is_safe_token(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '-'))
}

fn state_is_safe(state: &BlockState) -> bool {
    is_safe_token(&state.name) && state.properties.iter().all(|(k, v)| is_safe_token(k) && is_safe_token(v))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PastePlan {
    pub commands: VecDeque<String>,
    /// Blocs écartés car leur nom ou une propriété contient des caractères suspects.
    pub skipped_unsafe: u64,
    /// Blocs couverts par les commandes.
    pub blocks: u64,
}

/// `skip_air` : ne pas écraser le monde là où le schéma est vide (sinon le collage remplace tout).
/// Les blocs identiques consécutifs en X sont regroupés en `/fill` (max 32768 blocs par commande,
/// limite vanilla, jamais atteinte ici car une ligne est limitée à une largeur de région).
pub fn plan_paste(placed: &PlacedSchematic, skip_air: bool) -> PastePlan {
    let mut positions: Vec<(Pos, u32)> = placed.blocks.iter().map(|(p, i)| (*p, *i)).collect();
    positions.sort_by_key(|(p, _)| (p[1], p[2], p[0]));
    let mut plan = PastePlan::default();
    let mut i = 0;
    while i < positions.len() {
        let (pos, idx) = positions[i];
        let state = &placed.palette[idx as usize];
        if (skip_air && state.is_air()) || !state_is_safe(state) {
            if !state_is_safe(state) {
                plan.skipped_unsafe += 1;
            }
            i += 1;
            continue;
        }
        let mut run = 1;
        while i + run < positions.len() {
            let (np, ni) = positions[i + run];
            if ni == idx && np == [pos[0] + run as i32, pos[1], pos[2]] {
                run += 1;
            } else {
                break;
            }
        }
        let name = state_to_command_string(state);
        if run == 1 {
            plan.commands.push_back(format!("/setblock {} {} {} {}", pos[0], pos[1], pos[2], name));
        } else {
            plan.commands.push_back(format!(
                "/fill {} {} {} {} {} {} {}",
                pos[0], pos[1], pos[2], pos[0] + run as i32 - 1, pos[1], pos[2], name
            ));
        }
        plan.blocks += run as u64;
        i += run;
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn placed(blocks: &[(Pos, u32)], palette: Vec<BlockState>) -> PlacedSchematic {
        PlacedSchematic {
            palette,
            blocks: blocks.iter().cloned().collect::<HashMap<_, _>>(),
            ..Default::default()
        }
    }

    #[test]
    fn runs_become_fill_and_singles_setblock() {
        let mut stairs = BlockState::new("minecraft:oak_stairs");
        stairs.properties = vec![("half".into(), "bottom".into()), ("facing".into(), "east".into())];
        let p = placed(
            &[([0, 0, 0], 0), ([1, 0, 0], 0), ([2, 0, 0], 0), ([5, 0, 0], 0), ([0, 1, 0], 1)],
            vec![BlockState::new("minecraft:stone"), stairs],
        );
        let plan = plan_paste(&p, true);
        assert_eq!(
            plan.commands,
            vec![
                "/fill 0 0 0 2 0 0 minecraft:stone",
                "/setblock 5 0 0 minecraft:stone",
                "/setblock 0 1 0 minecraft:oak_stairs[facing=east,half=bottom]",
            ]
        );
        assert_eq!(plan.blocks, 5);
    }

    #[test]
    fn air_is_skipped_or_written() {
        let p = placed(&[([0, 0, 0], 0)], vec![BlockState::new("minecraft:air")]);
        assert!(plan_paste(&p, true).commands.is_empty());
        assert_eq!(plan_paste(&p, false).commands.len(), 1);
    }

    #[test]
    fn hostile_names_cannot_inject_commands() {
        let evil = BlockState::new("minecraft:stone 0 0 0\n/op me");
        let p = placed(&[([0, 0, 0], 0)], vec![evil]);
        let plan = plan_paste(&p, true);
        assert!(plan.commands.is_empty());
        assert_eq!(plan.skipped_unsafe, 1);
    }
}
