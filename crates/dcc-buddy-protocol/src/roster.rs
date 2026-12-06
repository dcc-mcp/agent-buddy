//! Canonical DCC-Buddy Artist-Role Roster & Color-Family Specification (`voxy.spec.v1`).
//!
//! Provides deterministic role metadata (primary color, 2.5D bevel color, accessory prop,
//! and Master Commander Crown eligibility) so DCC-MCP Gateway, DCC-CUA, and third-party
//! studio agents render consistent, high-contrast companions without ad-hoc hex codes.

use serde::{Deserialize, Serialize};

/// Canonical specialist role in a DCC / creative-studio pipeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyRole {
    /// Top-bezel Master Orchestrator (wears the exclusive 3-point Gold Commander Crown).
    #[default]
    Lead,
    /// Mesh modeling, sculpting, topology, and UV specialist.
    Model,
    /// Skeleton, IK/FK, constraints, and NURBS control specialist.
    Rig,
    /// Skin binding, weight painting, and deformer specialist.
    Skin,
    /// Keyframe, curve, timeline, and motion-cycle specialist.
    Anim,
    /// Channel Box, attribute tuning, and procedural parameter specialist.
    Param,
    /// Shading, lighting, turntable, and render/OBS lookdev specialist.
    Lookdev,
    /// VS Code, Python/MEL scripting, and documentation writer specialist.
    Code,
}

/// Iconic micro-prop anchored above or beside a companion's voxel body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyAccessory {
    /// Exclusive 3-point floating gold crown for the Master Orchestrator.
    CommanderCrown,
    /// Floating wireframe SubD cube for mesh modelers.
    WireframeCube,
    /// Floating IK joint diamond for riggers.
    JointDiamond,
    /// Mini weight-paint brush tip for skinning artists.
    WeightBrush,
    /// Keyframe diamond halo for animators.
    KeyframeHalo,
    /// Precision dial reticle for parameter tuners.
    ParamDial,
    /// Studio rim-light orb for lookdev & lighting artists.
    RimLightOrb,
    /// Floating `< >` code brackets for script/doc writers.
    CodeBrackets,
}

/// Complete visual identity token for one canonical [`BuddyRole`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuddyRoleSpec {
    pub role: BuddyRole,
    pub display_name: &'static str,
    pub color_family: &'static str,
    pub primary_hex: &'static str,
    pub bevel_hex: &'static str,
    pub primary_rgb: (u8, u8, u8),
    pub bevel_rgb: (u8, u8, u8),
    pub accessory: BuddyAccessory,
    pub is_master: bool,
    pub default_radius_pt: u8,
}

impl BuddyRole {
    /// All canonical roles in pipeline order.
    pub const ALL: [Self; 8] = [
        Self::Lead,
        Self::Model,
        Self::Rig,
        Self::Skin,
        Self::Anim,
        Self::Param,
        Self::Lookdev,
        Self::Code,
    ];

    /// Resolve the canonical visual specification for this role.
    #[must_use]
    pub const fn spec(self) -> BuddyRoleSpec {
        match self {
            Self::Lead => BuddyRoleSpec {
                role: Self::Lead,
                display_name: "Voxy Lead",
                color_family: "cyan",
                primary_hex: "#22D3EE",
                bevel_hex: "#0284C7",
                primary_rgb: (0x22, 0xD3, 0xEE),
                bevel_rgb: (0x02, 0x84, 0xC7),
                accessory: BuddyAccessory::CommanderCrown,
                is_master: true,
                default_radius_pt: 24,
            },
            Self::Model => BuddyRoleSpec {
                role: Self::Model,
                display_name: "Model",
                color_family: "tangerine",
                primary_hex: "#FB923C",
                bevel_hex: "#C2410C",
                primary_rgb: (0xFB, 0x92, 0x3C),
                bevel_rgb: (0xC2, 0x41, 0x0C),
                accessory: BuddyAccessory::WireframeCube,
                is_master: false,
                default_radius_pt: 18,
            },
            Self::Rig => BuddyRoleSpec {
                role: Self::Rig,
                display_name: "Rig",
                color_family: "violet",
                primary_hex: "#A78BFA",
                bevel_hex: "#6D28D9",
                primary_rgb: (0xA7, 0x8B, 0xFA),
                bevel_rgb: (0x6D, 0x28, 0xD9),
                accessory: BuddyAccessory::JointDiamond,
                is_master: false,
                default_radius_pt: 18,
            },
            Self::Skin => BuddyRoleSpec {
                role: Self::Skin,
                display_name: "Skin",
                color_family: "emerald",
                primary_hex: "#34D399",
                bevel_hex: "#059669",
                primary_rgb: (0x34, 0xD3, 0x99),
                bevel_rgb: (0x05, 0x96, 0x69),
                accessory: BuddyAccessory::WeightBrush,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Anim => BuddyRoleSpec {
                role: Self::Anim,
                display_name: "Anim",
                color_family: "coral",
                primary_hex: "#FB7185",
                bevel_hex: "#E11D48",
                primary_rgb: (0xFB, 0x71, 0x85),
                bevel_rgb: (0xE1, 0x1D, 0x48),
                accessory: BuddyAccessory::KeyframeHalo,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Param => BuddyRoleSpec {
                role: Self::Param,
                display_name: "Param",
                color_family: "gold",
                primary_hex: "#FACC15",
                bevel_hex: "#CA8A04",
                primary_rgb: (0xFA, 0xCC, 0x15),
                bevel_rgb: (0xCA, 0x8A, 0x04),
                accessory: BuddyAccessory::ParamDial,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Lookdev => BuddyRoleSpec {
                role: Self::Lookdev,
                display_name: "Lookdev",
                color_family: "azure",
                primary_hex: "#60A5FA",
                bevel_hex: "#2563EB",
                primary_rgb: (0x60, 0xA5, 0xFA),
                bevel_rgb: (0x25, 0x63, 0xEB),
                accessory: BuddyAccessory::RimLightOrb,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Code => BuddyRoleSpec {
                role: Self::Code,
                display_name: "Code",
                color_family: "orchid",
                primary_hex: "#E879F9",
                bevel_hex: "#A21CAF",
                primary_rgb: (0xE8, 0x79, 0xF9),
                bevel_rgb: (0xA2, 0x1C, 0xAF),
                accessory: BuddyAccessory::CodeBrackets,
                is_master: false,
                default_radius_pt: 17,
            },
        }
    }
}

impl std::str::FromStr for BuddyRole {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "lead" | "master" | "orchestrator" => Ok(Self::Lead),
            "model" | "sculpt" => Ok(Self::Model),
            "rig" => Ok(Self::Rig),
            "skin" | "weight" => Ok(Self::Skin),
            "anim" | "animation" => Ok(Self::Anim),
            "param" | "channel" => Ok(Self::Param),
            "lookdev" | "light" | "render" => Ok(Self::Lookdev),
            "code" | "script" | "docs" => Ok(Self::Code),
            other => Err(format!("unknown BuddyRole: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn only_lead_wears_commander_crown() {
        for role in BuddyRole::ALL {
            let spec = role.spec();
            if role == BuddyRole::Lead {
                assert!(spec.is_master);
                assert_eq!(spec.accessory, BuddyAccessory::CommanderCrown);
            } else {
                assert!(!spec.is_master);
                assert_ne!(spec.accessory, BuddyAccessory::CommanderCrown);
            }
        }
    }

    #[test]
    fn all_roles_have_distinct_primary_colors_and_accessories() {
        let colors: HashSet<_> = BuddyRole::ALL
            .iter()
            .map(|r| r.spec().primary_hex)
            .collect();
        let props: HashSet<_> = BuddyRole::ALL
            .iter()
            .map(|r| format!("{:?}", r.spec().accessory))
            .collect();
        assert_eq!(colors.len(), BuddyRole::ALL.len());
        assert_eq!(props.len(), BuddyRole::ALL.len());
    }
}
