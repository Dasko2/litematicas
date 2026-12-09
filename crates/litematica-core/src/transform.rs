//! Rotation et miroir d'un placement : positions et états de blocs.
//!
//! Conventions de Minecraft : rotation horaire vue du dessus (nord → est → sud → ouest),
//! `LeftRight` inverse l'axe Z (nord ↔ sud), `FrontBack` inverse l'axe X (est ↔ ouest).
//! Le miroir est appliqué avant la rotation, comme dans Litematica.
//!
//! Propriétés d'état prises en charge : `facing`, `axis`, `rotation` (0..15), les quatre
//! connexions `north`/`east`/`south`/`west` (clôtures, murets, vitres, redstone, vignes…),
//! `shape` des escaliers et des rails, `hinge` des portes, `type` left/right des coffres.
//! Les autres propriétés sont laissées telles quelles.

use crate::litematic::BlockState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rotation {
    #[default]
    None,
    Cw90,
    Cw180,
    Ccw90,
}

impl Rotation {
    pub fn quarter_turns(self) -> u8 {
        match self {
            Rotation::None => 0,
            Rotation::Cw90 => 1,
            Rotation::Cw180 => 2,
            Rotation::Ccw90 => 3,
        }
    }

    pub fn from_quarter_turns(n: u8) -> Self {
        match n % 4 {
            0 => Rotation::None,
            1 => Rotation::Cw90,
            2 => Rotation::Cw180,
            _ => Rotation::Ccw90,
        }
    }

    /// Cumul de deux rotations (`BlockRotation.add` de malilib).
    pub fn add(self, other: Rotation) -> Rotation {
        Self::from_quarter_turns(self.quarter_turns() + other.quarter_turns())
    }

    /// Rotation inverse (`getReverseRotation`).
    pub fn reverse(self) -> Rotation {
        Self::from_quarter_turns((4 - self.quarter_turns()) % 4)
    }

    /// Fait tourner un décalage (x, z) autour de l'origine.
    pub fn apply_xz(self, x: i32, z: i32) -> (i32, i32) {
        match self {
            Rotation::None => (x, z),
            Rotation::Cw90 => (-z, x),
            Rotation::Cw180 => (-x, -z),
            Rotation::Ccw90 => (z, -x),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mirror {
    #[default]
    None,
    /// Inverse l'axe Z (nord ↔ sud).
    LeftRight,
    /// Inverse l'axe X (est ↔ ouest).
    FrontBack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transform {
    pub rotation: Rotation,
    pub mirror: Mirror,
}

const HORIZONTAL: [&str; 4] = ["north", "east", "south", "west"];

impl Transform {
    pub const IDENTITY: Transform = Transform { rotation: Rotation::None, mirror: Mirror::None };

    pub fn new(rotation: Rotation, mirror: Mirror) -> Self {
        Self { rotation, mirror }
    }

    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// Miroir puis rotation autour de l'origine (`PositionUtils.getTransformedBlockPos`).
    pub fn apply_pos(&self, p: [i32; 3]) -> [i32; 3] {
        let [mut x, y, mut z] = p;
        match self.mirror {
            Mirror::None => {}
            Mirror::LeftRight => z = -z,
            Mirror::FrontBack => x = -x,
        }
        let (x, z) = self.rotation.apply_xz(x, z);
        [x, y, z]
    }

    /// Opération inverse de `apply_pos` (`PositionUtils.getReverseTransformedBlockPos`) :
    /// rotation inverse, puis miroir.
    pub fn reverse_pos(&self, p: [i32; 3]) -> [i32; 3] {
        let [x, y, mut z] = p;
        let (mut x, z2) = self.rotation.reverse().apply_xz(x, z);
        z = z2;
        match self.mirror {
            Mirror::None => {}
            Mirror::LeftRight => z = -z,
            Mirror::FrontBack => x = -x,
        }
        [x, y, z]
    }

    /// Transforme un nom de direction (`north`, `up`…). Les directions verticales sont inchangées.
    fn dir(&self, d: &str) -> String {
        let mut d = d;
        let mirrored;
        match (self.mirror, d) {
            (Mirror::LeftRight, "north") => mirrored = "south",
            (Mirror::LeftRight, "south") => mirrored = "north",
            (Mirror::FrontBack, "east") => mirrored = "west",
            (Mirror::FrontBack, "west") => mirrored = "east",
            _ => mirrored = d,
        }
        d = mirrored;
        match HORIZONTAL.iter().position(|h| *h == d) {
            Some(i) => HORIZONTAL[(i + self.rotation.quarter_turns() as usize) % 4].to_string(),
            None => d.to_string(),
        }
    }

    fn rotation_value(&self, r: i32) -> i32 {
        let r = match self.mirror {
            Mirror::None => r,
            Mirror::LeftRight => 8 - r,
            Mirror::FrontBack => -r,
        };
        (r + 4 * self.rotation.quarter_turns() as i32).rem_euclid(16)
    }

    fn rail_shape(&self, v: &str) -> Option<String> {
        let (ascending, rest) = match v.strip_prefix("ascending_") {
            Some(r) => (true, r),
            None => (false, v),
        };
        let parts: Vec<&str> = rest.split('_').collect();
        if !parts.iter().all(|p| HORIZONTAL.contains(p)) {
            return None;
        }
        let dirs: Vec<String> = parts.iter().map(|p| self.dir(p)).collect();
        let ns = |d: &str| d == "north" || d == "south";
        Some(match (ascending, dirs.as_slice()) {
            (true, [d]) => format!("ascending_{d}"),
            (false, [a, b]) => match (ns(a), ns(b)) {
                (true, true) => "north_south".to_string(),
                (false, false) => "east_west".to_string(),
                (true, false) => format!("{a}_{b}"),
                (false, true) => format!("{b}_{a}"),
            },
            _ => return None,
        })
    }

    /// Transforme un état de bloc. Le résultat a ses propriétés triées.
    pub fn apply_state(&self, s: &BlockState) -> BlockState {
        if self.is_identity() {
            return s.clone().normalized();
        }
        let mirrored = self.mirror != Mirror::None;
        let odd_turn = self.rotation.quarter_turns() % 2 == 1;
        let swap_lr = |v: &str| -> String {
            v.replace("_left", "_TMP").replace("_right", "_left").replace("_TMP", "_right")
        };

        let mut connections: Vec<(String, String)> = Vec::new();
        let mut out = BlockState { name: s.name.clone(), properties: Vec::new() };
        for (k, v) in &s.properties {
            match k.as_str() {
                "north" | "east" | "south" | "west" => connections.push((self.dir(k), v.clone())),
                "facing" => out.properties.push((k.clone(), self.dir(v))),
                "axis" => {
                    let nv = match (odd_turn, v.as_str()) {
                        (true, "x") => "z",
                        (true, "z") => "x",
                        _ => v.as_str(),
                    };
                    out.properties.push((k.clone(), nv.to_string()));
                }
                "rotation" => match v.parse::<i32>() {
                    Ok(r) => out.properties.push((k.clone(), self.rotation_value(r).to_string())),
                    Err(_) => out.properties.push((k.clone(), v.clone())),
                },
                "shape" => {
                    let nv = if let Some(r) = self.rail_shape(v) {
                        r
                    } else if mirrored && (v.contains("_left") || v.contains("_right")) {
                        swap_lr(v)
                    } else {
                        v.clone()
                    };
                    out.properties.push((k.clone(), nv));
                }
                "hinge" | "type" if mirrored && (v == "left" || v == "right") => {
                    let nv = if v == "left" { "right" } else { "left" };
                    out.properties.push((k.clone(), nv.to_string()));
                }
                _ => out.properties.push((k.clone(), v.clone())),
            }
        }
        out.properties.extend(connections);
        out.normalized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, props: &[(&str, &str)]) -> BlockState {
        BlockState {
            name: name.into(),
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    #[test]
    fn positions_rotate_clockwise_like_minecraft() {
        let cw = Transform::new(Rotation::Cw90, Mirror::None);
        // nord (0,-1) → est (1,0)
        assert_eq!(cw.apply_pos([0, 5, -1]), [1, 5, 0]);
        let ccw = Transform::new(Rotation::Ccw90, Mirror::None);
        assert_eq!(ccw.apply_pos([1, 0, 0]), [0, 0, -1]);
        assert_eq!(Transform::new(Rotation::Cw180, Mirror::None).apply_pos([2, 1, 3]), [-2, 1, -3]);
    }

    #[test]
    fn four_quarter_turns_are_identity() {
        let t = Transform::new(Rotation::Cw90, Mirror::None);
        let mut p = [3, 2, -7];
        for _ in 0..4 {
            p = t.apply_pos(p);
        }
        assert_eq!(p, [3, 2, -7]);
    }

    #[test]
    fn mirror_flips_the_right_axis() {
        assert_eq!(Transform::new(Rotation::None, Mirror::LeftRight).apply_pos([1, 2, 3]), [1, 2, -3]);
        assert_eq!(Transform::new(Rotation::None, Mirror::FrontBack).apply_pos([1, 2, 3]), [-1, 2, 3]);
    }

    #[test]
    fn mirror_is_applied_before_rotation() {
        let t = Transform::new(Rotation::Cw90, Mirror::LeftRight);
        // (0,-1) → miroir z → (0,1) → cw90 → (-1,0)
        assert_eq!(t.apply_pos([0, 0, -1]), [-1, 0, 0]);
    }

    #[test]
    fn facing_axis_and_rotation_properties() {
        let cw = Transform::new(Rotation::Cw90, Mirror::None);
        assert_eq!(cw.apply_state(&st("minecraft:furnace", &[("facing", "north")])).property("facing"), Some("east"));
        assert_eq!(cw.apply_state(&st("minecraft:hopper", &[("facing", "down")])).property("facing"), Some("down"));
        assert_eq!(cw.apply_state(&st("minecraft:oak_log", &[("axis", "x")])).property("axis"), Some("z"));
        assert_eq!(cw.apply_state(&st("minecraft:oak_log", &[("axis", "y")])).property("axis"), Some("y"));
        assert_eq!(cw.apply_state(&st("minecraft:oak_sign", &[("rotation", "0")])).property("rotation"), Some("4"));
        let lr = Transform::new(Rotation::None, Mirror::LeftRight);
        // sud (0) ↔ nord (8)
        assert_eq!(lr.apply_state(&st("minecraft:oak_sign", &[("rotation", "0")])).property("rotation"), Some("8"));
        let fb = Transform::new(Rotation::None, Mirror::FrontBack);
        // ouest (4) ↔ est (12)
        assert_eq!(fb.apply_state(&st("minecraft:oak_sign", &[("rotation", "4")])).property("rotation"), Some("12"));
    }

    #[test]
    fn connections_follow_the_rotation() {
        let cw = Transform::new(Rotation::Cw90, Mirror::None);
        let fence = st("minecraft:oak_fence", &[("north", "true"), ("east", "false"), ("south", "false"), ("west", "false")]);
        let r = cw.apply_state(&fence);
        assert_eq!(r.property("east"), Some("true"));
        assert_eq!(r.property("north"), Some("false"));
    }

    #[test]
    fn stairs_and_doors_swap_sides_under_mirror() {
        let lr = Transform::new(Rotation::None, Mirror::LeftRight);
        let stairs = st("minecraft:oak_stairs", &[("facing", "north"), ("shape", "inner_left")]);
        let r = lr.apply_state(&stairs);
        assert_eq!(r.property("facing"), Some("south"));
        assert_eq!(r.property("shape"), Some("inner_right"));
        let door = st("minecraft:oak_door", &[("hinge", "left")]);
        assert_eq!(lr.apply_state(&door).property("hinge"), Some("right"));
        let chest = st("minecraft:chest", &[("type", "left"), ("facing", "east")]);
        let r = lr.apply_state(&chest);
        assert_eq!(r.property("type"), Some("right"));
        assert_eq!(r.property("facing"), Some("east"));
    }

    #[test]
    fn rail_shapes() {
        let cw = Transform::new(Rotation::Cw90, Mirror::None);
        let shape = |s: &str| cw.apply_state(&st("minecraft:rail", &[("shape", s)])).property("shape").unwrap().to_string();
        assert_eq!(shape("north_south"), "east_west");
        assert_eq!(shape("east_west"), "north_south");
        assert_eq!(shape("ascending_north"), "ascending_east");
        // sud-est tourne en sud-ouest
        assert_eq!(shape("south_east"), "south_west");
        assert_eq!(shape("north_east"), "south_east");
    }

    #[test]
    fn output_properties_are_sorted() {
        let cw = Transform::new(Rotation::Cw90, Mirror::None);
        let r = cw.apply_state(&st("minecraft:x", &[("waterlogged", "false"), ("facing", "north")]));
        assert_eq!(r.properties[0].0, "facing");
    }
}
