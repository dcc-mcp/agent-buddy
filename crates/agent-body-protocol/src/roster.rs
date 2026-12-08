//! Canonical Agent Body Artist-Role Roster & Color-Family Specification (`voxy.spec.v1`).
//!
//! Provides deterministic role metadata (primary color, 2.5D bevel color, accessory prop,
//! and Master Commander Crown eligibility) so DCC-MCP Gateway, DCC-CUA, and third-party
//! studio agents render consistent, high-contrast companions without ad-hoc hex codes.

use serde::{Deserialize, Serialize};

pub use BodyAccessory as BuddyAccessory;
pub use BodyRole as BuddyRole;
pub use BodyRoleSpec as BuddyRoleSpec;

/// Canonical specialist role in a DCC / creative-studio pipeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyRole {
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
pub enum BodyAccessory {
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

/// Complete visual identity token for one canonical [`BodyRole`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyRoleSpec {
    pub role: BodyRole,
    pub display_name: &'static str,
    pub color_family: &'static str,
    pub primary_hex: &'static str,
    pub bevel_hex: &'static str,
    pub primary_rgb: (u8, u8, u8),
    pub bevel_rgb: (u8, u8, u8),
    pub accessory: BodyAccessory,
    pub is_master: bool,
    pub default_radius_pt: u8,
}

impl BodyRole {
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
    pub const fn spec(self) -> BodyRoleSpec {
        match self {
            Self::Lead => BodyRoleSpec {
                role: Self::Lead,
                display_name: "Voxy Lead",
                color_family: "cyan",
                primary_hex: "#16B9E6",
                bevel_hex: "#13659E",
                primary_rgb: (0x16, 0xB9, 0xE6),
                bevel_rgb: (0x13, 0x65, 0x9E),
                accessory: BodyAccessory::CommanderCrown,
                is_master: true,
                default_radius_pt: 24,
            },
            Self::Model => BodyRoleSpec {
                role: Self::Model,
                display_name: "Model",
                color_family: "blue",
                primary_hex: "#3B82F6",
                bevel_hex: "#254EB6",
                primary_rgb: (0x3B, 0x82, 0xF6),
                bevel_rgb: (0x25, 0x4E, 0xB6),
                accessory: BodyAccessory::WireframeCube,
                is_master: false,
                default_radius_pt: 18,
            },
            Self::Rig => BodyRoleSpec {
                role: Self::Rig,
                display_name: "Rig",
                color_family: "violet",
                primary_hex: "#8B5CF6",
                bevel_hex: "#433EB6",
                primary_rgb: (0x8B, 0x5C, 0xF6),
                bevel_rgb: (0x43, 0x3E, 0xB6),
                accessory: BodyAccessory::JointDiamond,
                is_master: false,
                default_radius_pt: 18,
            },
            Self::Skin => BodyRoleSpec {
                role: Self::Skin,
                display_name: "Skin",
                color_family: "emerald",
                primary_hex: "#10B981",
                bevel_hex: "#116578",
                primary_rgb: (0x10, 0xB9, 0x81),
                bevel_rgb: (0x11, 0x65, 0x78),
                accessory: BodyAccessory::WeightBrush,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Anim => BodyRoleSpec {
                role: Self::Anim,
                display_name: "Anim",
                color_family: "crimson",
                primary_hex: "#F43F5E",
                bevel_hex: "#6D3063",
                primary_rgb: (0xF4, 0x3F, 0x5E),
                bevel_rgb: (0x6D, 0x30, 0x63),
                accessory: BodyAccessory::KeyframeHalo,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Param => BodyRoleSpec {
                role: Self::Param,
                display_name: "Param",
                color_family: "amber",
                primary_hex: "#F59E0B",
                bevel_hex: "#6D5B37",
                primary_rgb: (0xF5, 0x9E, 0x0B),
                bevel_rgb: (0x6D, 0x5B, 0x37),
                accessory: BodyAccessory::ParamDial,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Lookdev => BodyRoleSpec {
                role: Self::Lookdev,
                display_name: "Lookdev",
                color_family: "orange",
                primary_hex: "#F97316",
                bevel_hex: "#6F473C",
                primary_rgb: (0xF9, 0x73, 0x16),
                bevel_rgb: (0x6F, 0x47, 0x3C),
                accessory: BodyAccessory::RimLightOrb,
                is_master: false,
                default_radius_pt: 17,
            },
            Self::Code => BodyRoleSpec {
                role: Self::Code,
                display_name: "Code",
                color_family: "magenta",
                primary_hex: "#EC4899",
                bevel_hex: "#6A3485",
                primary_rgb: (0xEC, 0x48, 0x99),
                bevel_rgb: (0x6A, 0x34, 0x85),
                accessory: BodyAccessory::CodeBrackets,
                is_master: false,
                default_radius_pt: 17,
            },
        }
    }
}

impl std::str::FromStr for BodyRole {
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
            other => Err(format!("unknown BodyRole: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn only_lead_wears_commander_crown() {
        for role in BodyRole::ALL {
            let spec = role.spec();
            if role == BodyRole::Lead {
                assert!(spec.is_master);
                assert_eq!(spec.accessory, BodyAccessory::CommanderCrown);
            } else {
                assert!(!spec.is_master);
                assert_ne!(spec.accessory, BodyAccessory::CommanderCrown);
            }
        }
    }

    #[test]
    fn all_roles_have_distinct_primary_colors_and_accessories() {
        let colors: HashSet<_> = BodyRole::ALL.iter().map(|r| r.spec().primary_hex).collect();
        let props: HashSet<_> = BodyRole::ALL
            .iter()
            .map(|r| format!("{:?}", r.spec().accessory))
            .collect();
        assert_eq!(colors.len(), BodyRole::ALL.len());
        assert_eq!(props.len(), BodyRole::ALL.len());
    }
}
