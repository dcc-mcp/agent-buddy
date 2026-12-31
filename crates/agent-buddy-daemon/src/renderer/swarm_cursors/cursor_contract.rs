//! Shared versioned Buddy cursor contract loader and presentation resolver.
//!
//! Consumes `studio/cursors/contract.json` pinned from `dcc-mcp/artwork` without
//! hardcoding the role roster. Existing conversation portraits (`studio/portraits/`)
//! and full companion bodies (`studio/pets/`) remain untouched; this module
//! governs cursor presentation, hotspot scaling, SHA-256 integrity verification,
//! reduced-motion semantics, and user takeover handoff.

use std::collections::BTreeMap;
#[cfg(test)]
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use agent_buddy_protocol::skin::{
    SWARM_SKIN_SCHEMA, SwarmBodyShape, SwarmSkinBrand, SwarmSkinEffects, SwarmSkinGeometry,
    SwarmSkinMotion, SwarmSkinPalette, SwarmSkinParticles, SwarmSkinPet, SwarmSkinSpec,
    SwarmSkinSprites, SwarmSplitPolicy,
};
#[cfg(any(windows, test))]
use agent_buddy_protocol::skin::{SwarmCursorEffect, SwarmCursorImpression, SwarmCursorTool};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[cfg(any(windows, test))]
use super::sprites::{DecodedSprite, decode_png_bytes};

/// Pinned contract JSON bundled with the daemon for zero-I/O portable lookup.
pub(crate) const BUNDLED_CONTRACT_JSON: &str =
    include_str!("../../../studio/cursors/contract.json");

/// Duration of the transient click pose before restoring the semantic state.
#[cfg(any(windows, test))]
pub(crate) const CLICK_POSE_MS: u64 = 150;

/// Canonical 16-state vocabulary from the shared Artwork cursor contract:
/// 12 runtime action states plus 4 presentation overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CursorState {
    // 12 runtime actions
    Idle,
    Observe,
    Click,
    Drag,
    Scroll,
    Text,
    Key,
    Navigate,
    App,
    Transfer,
    Record,
    System,
    // 4 presentation overrides (no new CUA protocol enum values)
    Waiting,
    Done,
    Failed,
    Takeover,
}

impl CursorState {
    pub(crate) const ALL: [Self; 16] = [
        Self::Idle,
        Self::Observe,
        Self::Click,
        Self::Drag,
        Self::Scroll,
        Self::Text,
        Self::Key,
        Self::Navigate,
        Self::App,
        Self::Transfer,
        Self::Record,
        Self::System,
        Self::Waiting,
        Self::Done,
        Self::Failed,
        Self::Takeover,
    ];

    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Observe => "observe",
            Self::Click => "click",
            Self::Drag => "drag",
            Self::Scroll => "scroll",
            Self::Text => "text",
            Self::Key => "key",
            Self::Navigate => "navigate",
            Self::App => "app",
            Self::Transfer => "transfer",
            Self::Record => "record",
            Self::System => "system",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Takeover => "takeover",
        }
    }

    #[must_use]
    pub(crate) const fn hides_portrait(self) -> bool {
        matches!(self, Self::Takeover)
    }

    /// Map existing typed runtime signals onto the shared 16-state contract.
    ///
    /// Preserves honest feedback rules:
    /// - `takeover` always hides the Agent portrait and returns native ownership.
    /// - `failed` is selected only when reported by the runtime.
    /// - `done` is selected only after a confirmed completion receipt.
    #[cfg(any(windows, test))]
    #[must_use]
    pub(crate) fn from_runtime(
        tool: SwarmCursorTool,
        effect: SwarmCursorEffect,
        impression: Option<SwarmCursorImpression>,
        takeover: bool,
        confirmed_done: bool,
        reported_failed: bool,
        waiting: bool,
    ) -> Self {
        if takeover {
            return Self::Takeover;
        }
        if reported_failed {
            return Self::Failed;
        }
        if confirmed_done {
            return Self::Done;
        }
        if waiting || matches!(impression, Some(SwarmCursorImpression::Wait)) {
            return Self::Waiting;
        }
        if matches!(
            effect,
            SwarmCursorEffect::Seek | SwarmCursorEffect::Scan | SwarmCursorEffect::Assemble
        ) {
            return Self::Observe;
        }
        match tool {
            SwarmCursorTool::Pointer => Self::Idle,
            SwarmCursorTool::Click => Self::Click,
            SwarmCursorTool::Drag
            | SwarmCursorTool::Brush
            | SwarmCursorTool::Pen
            | SwarmCursorTool::Marquee => Self::Drag,
            SwarmCursorTool::Type => Self::Text,
            SwarmCursorTool::Inspect => Self::Observe,
            SwarmCursorTool::RigAxis | SwarmCursorTool::Gizmo | SwarmCursorTool::NodeWire => {
                Self::App
            }
            SwarmCursorTool::Relay => Self::Transfer,
        }
    }

    /// Apply click-pose timing and reduced-motion rules without moving the hotspot.
    #[cfg(any(windows, test))]
    #[must_use]
    pub(crate) const fn effective(
        self,
        base_state: Self,
        click_elapsed_ms: u64,
        reduced_motion: bool,
    ) -> Self {
        if matches!(self, Self::Takeover) {
            return Self::Takeover;
        }
        if matches!(self, Self::Click) && (reduced_motion || click_elapsed_ms >= CLICK_POSE_MS) {
            return base_state;
        }
        self
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub(crate) struct CursorAssetEntry {
    pub(crate) path: String,
    pub(crate) sha256: String,
    #[serde(default)]
    pub(crate) width: Option<u32>,
    #[serde(default)]
    pub(crate) height: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub(crate) struct SharedAssets {
    pub(crate) takeover: CursorAssetEntry,
    #[serde(default)]
    pub(crate) preview: Option<CursorAssetEntry>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub(crate) struct CursorRole {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) variant: Option<String>,
    pub(crate) source: String,
    #[serde(default)]
    pub(crate) accent: Option<String>,
    /// Studio profile roles expose `slots` (`idle`, `look`, `work`, `happy`, `warn`).
    #[serde(default)]
    pub(crate) slots: BTreeMap<String, CursorAssetEntry>,
    /// Portrait variant roles expose `sources` (`idle`, `observe`, `click`, `app`, `done`, `failed`).
    #[serde(default)]
    pub(crate) sources: BTreeMap<String, CursorAssetEntry>,
    pub(crate) states: BTreeMap<String, String>,
}

impl CursorRole {
    #[must_use]
    pub(crate) fn asset_for_slot(&self, slot: &str) -> Option<&CursorAssetEntry> {
        self.slots.get(slot).or_else(|| self.sources.get(slot))
    }

    #[must_use]
    pub(crate) fn is_portrait_variant(&self) -> bool {
        self.kind == "portrait_variant" || self.variant.as_deref() == Some("portrait")
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub(crate) struct CursorContract {
    pub(crate) schema_version: u32,
    pub(crate) version: String,
    pub(crate) name: String,
    pub(crate) studio_version: String,
    pub(crate) baseline_commit: String,
    pub(crate) logical_size: u32,
    pub(crate) logical_anchor: [u32; 2],
    pub(crate) native_cursor_sizes: Vec<u32>,
    pub(crate) shared_assets: SharedAssets,
    pub(crate) roles: BTreeMap<String, CursorRole>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedCursorAsset {
    pub(crate) role_key: String,
    pub(crate) state: CursorState,
    pub(crate) path: String,
    pub(crate) sha256: String,
    pub(crate) logical_size: u32,
    pub(crate) logical_anchor: [u32; 2],
    pub(crate) hide_portrait: bool,
}

#[cfg(test)]
impl ResolvedCursorAsset {
    #[must_use]
    pub(crate) fn hotspot_for_size(&self, physical_size: u32) -> (u32, u32) {
        scale_hotspot(self.logical_anchor, self.logical_size, physical_size)
    }
}

/// Scale logical anchor `[x, y]` proportionally to the target physical pixel size.
#[cfg(test)]
#[must_use]
pub(crate) fn scale_hotspot(anchor: [u32; 2], logical_size: u32, physical_size: u32) -> (u32, u32) {
    if logical_size == 0 || physical_size == 0 {
        return (0, 0);
    }
    let scale = f64::from(physical_size) / f64::from(logical_size);
    let max_coord = physical_size.saturating_sub(1);
    let hx = ((f64::from(anchor[0]) * scale).round() as u32).min(max_coord);
    let hy = ((f64::from(anchor[1]) * scale).round() as u32).min(max_coord);
    (hx, hy)
}

fn validate_relative_studio_path(path: &str) -> Result<(), String> {
    if !path.starts_with("studio/")
        || path.contains("..")
        || path.contains('\\')
        || path.contains('\0')
    {
        return Err(format!("invalid cursor asset path '{path}'"));
    }
    Ok(())
}

fn validate_sha256_hex(digest: &str) -> Result<(), String> {
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid sha256 digest '{digest}'"));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

impl CursorContract {
    /// Parse and strictly validate a cursor contract manifest (fail-closed).
    pub(crate) fn from_json_str(json: &str) -> Result<Self, String> {
        let contract: Self = serde_json::from_str(json)
            .map_err(|err| format!("failed to parse cursor contract: {err}"))?;
        contract.validate()?;
        Ok(contract)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err(format!(
                "unsupported cursor contract schema_version {}",
                self.schema_version
            ));
        }
        if self.logical_size == 0 {
            return Err("cursor contract logical_size must be > 0".into());
        }
        if self.logical_anchor[0] >= self.logical_size
            || self.logical_anchor[1] >= self.logical_size
        {
            return Err("cursor contract logical_anchor is outside logical_size".into());
        }
        if self.roles.is_empty() {
            return Err("cursor contract must declare at least one role".into());
        }
        validate_relative_studio_path(&self.shared_assets.takeover.path)?;
        validate_sha256_hex(&self.shared_assets.takeover.sha256)?;

        for (key, role) in &self.roles {
            validate_relative_studio_path(&role.source)?;
            for (slot, entry) in role.slots.iter().chain(role.sources.iter()) {
                validate_relative_studio_path(&entry.path)
                    .map_err(|e| format!("{key}.{slot}: {e}"))?;
                validate_sha256_hex(&entry.sha256).map_err(|e| format!("{key}.{slot}: {e}"))?;
            }
            for state in CursorState::ALL {
                let target = role
                    .states
                    .get(state.as_str())
                    .ok_or_else(|| format!("role '{key}' is missing state '{}'", state.as_str()))?;
                if target != "takeover" && role.asset_for_slot(target).is_none() {
                    return Err(format!(
                        "role '{key}' state '{}' references unknown slot '{target}'",
                        state.as_str()
                    ));
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn hotspot_for_size(&self, physical_size: u32) -> (u32, u32) {
        scale_hotspot(self.logical_anchor, self.logical_size, physical_size)
    }

    /// Dynamically iterate all registered role keys without hardcoding.
    #[allow(dead_code)]
    pub(crate) fn role_keys(&self) -> impl Iterator<Item = &str> {
        self.roles.keys().map(String::as_str)
    }

    /// Resolve the asset entry and presentation metadata for `(role_key, state)`.
    ///
    /// Returns `None` on unknown role or unmapped state so callers fall back
    /// cleanly to the host's safe native pointer.
    #[must_use]
    pub(crate) fn resolve_asset(
        &self,
        role_key: &str,
        state: CursorState,
    ) -> Option<ResolvedCursorAsset> {
        if state.hides_portrait() {
            return Some(ResolvedCursorAsset {
                role_key: role_key.to_owned(),
                state,
                path: self.shared_assets.takeover.path.clone(),
                sha256: self.shared_assets.takeover.sha256.clone(),
                logical_size: self.logical_size,
                logical_anchor: self.logical_anchor,
                hide_portrait: true,
            });
        }
        let role = self.roles.get(role_key)?;
        let slot = role.states.get(state.as_str())?;
        if slot == "takeover" {
            return Some(ResolvedCursorAsset {
                role_key: role_key.to_owned(),
                state: CursorState::Takeover,
                path: self.shared_assets.takeover.path.clone(),
                sha256: self.shared_assets.takeover.sha256.clone(),
                logical_size: self.logical_size,
                logical_anchor: self.logical_anchor,
                hide_portrait: true,
            });
        }
        let entry = role.asset_for_slot(slot)?;
        Some(ResolvedCursorAsset {
            role_key: role_key.to_owned(),
            state,
            path: entry.path.clone(),
            sha256: entry.sha256.clone(),
            logical_size: self.logical_size,
            logical_anchor: self.logical_anchor,
            hide_portrait: false,
        })
    }

    /// Verify a candidate byte slice matches the contract's declared SHA-256.
    pub(crate) fn verify_bytes(expected_sha256: &str, bytes: &[u8]) -> Result<(), String> {
        let actual = sha256_hex(bytes);
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            return Err(format!(
                "cursor asset SHA-256 mismatch: expected {expected_sha256}, got {actual}"
            ));
        }
        Ok(())
    }

    /// Load and SHA-256 verify an asset from a local `studio/` root directory.
    ///
    /// Upstream specialist paths (`studio/specialists/...`) resolve to their
    /// existing local mirror under `studio/pets/...` when not directly present,
    /// avoiding duplicate asset copies.
    #[cfg(test)]
    pub(crate) fn load_and_verify_from_root(
        studio_root: &Path,
        relative_path: &str,
        expected_sha256: &str,
    ) -> Result<Vec<u8>, String> {
        validate_relative_studio_path(relative_path)?;
        validate_sha256_hex(expected_sha256)?;
        let candidate = resolve_local_mirror(studio_root, relative_path);
        let bytes = std::fs::read(&candidate).map_err(|err| {
            format!(
                "failed to read cursor asset '{}': {err}",
                candidate.display()
            )
        })?;
        Self::verify_bytes(expected_sha256, &bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
fn resolve_local_mirror(studio_root: &Path, relative_path: &str) -> PathBuf {
    let direct = studio_root.join(relative_path);
    if direct.is_file() {
        return direct;
    }
    if let Some(rest) = relative_path.strip_prefix("studio/specialists/") {
        let mirrored = studio_root.join("studio/pets").join(rest);
        if mirrored.is_file() {
            return mirrored;
        }
    }
    direct
}

/// Process-wide validated cursor contract loaded from the pinned Artwork JSON.
pub(crate) fn bundled_contract() -> &'static CursorContract {
    static CONTRACT: LazyLock<CursorContract> = LazyLock::new(|| {
        CursorContract::from_json_str(BUNDLED_CONTRACT_JSON)
            .expect("bundled Artwork cursor contract must be valid")
    });
    &CONTRACT
}

/// Return the cursor-contract role key for a `cursor:<role>` skin ID, if it
/// exists in the bundled contract manifest.
#[allow(dead_code)]
#[must_use]
pub(crate) fn role_key_for_skin_id(skin_id: &str) -> Option<&str> {
    let key = skin_id
        .strip_prefix("cursor:")
        .or_else(|| skin_id.strip_prefix("CURSOR:"))?;
    if bundled_contract().roles.contains_key(key) {
        Some(key)
    } else {
        None
    }
}

/// Build a portable [`SwarmSkinSpec`] for an advertised `cursor:<role>` entry
/// so `skin show`, `skin validate`, and `default_skin` all resolve cleanly.
pub(crate) fn build_skin_spec_for_role(role_key: &str) -> Result<SwarmSkinSpec, String> {
    let contract = bundled_contract();
    let role = contract
        .roles
        .get(role_key)
        .ok_or_else(|| format!("unknown cursor contract role '{role_key}'"))?;

    if !role.is_portrait_variant()
        && let Some(pack) = super::studio::Pack::find(role_key)
    {
        let mut skin = pack.skin.clone();
        skin.id = format!("cursor:{role_key}");
        skin.name = role.name.clone();
        return Ok(skin);
    }

    let encode_state = |state: CursorState| -> Result<String, String> {
        let asset = contract.resolve_asset(role_key, state).ok_or_else(|| {
            format!(
                "cursor role '{role_key}' missing state '{}'",
                state.as_str()
            )
        })?;
        let bytes = bundled_cursor_variant_bytes(&asset.path).ok_or_else(|| {
            format!(
                "cursor role '{role_key}' asset '{}' is not bundled",
                asset.path
            )
        })?;
        CursorContract::verify_bytes(&asset.sha256, bytes)?;
        Ok(format!(
            "data:image/png;base64,{}",
            BASE64_STANDARD.encode(bytes)
        ))
    };

    let mut palette = SwarmSkinPalette::default();
    if let Some(accent) = role.accent.as_deref() {
        palette.primary = accent.to_owned();
    }
    let sprites = SwarmSkinSprites {
        idle: Some(encode_state(CursorState::Idle)?),
        look: Some(encode_state(CursorState::Observe)?),
        work: Some(encode_state(CursorState::App)?),
        happy: Some(encode_state(CursorState::Done)?),
        warn: Some(encode_state(CursorState::Failed)?),
        flip_with_gaze: false,
        accent_ring: false,
        scale: 1.0,
    };
    let particles = SwarmSkinParticles {
        count: 0,
        ..Default::default()
    };

    Ok(SwarmSkinSpec {
        schema: SWARM_SKIN_SCHEMA.to_owned(),
        id: format!("cursor:{role_key}"),
        name: role.name.clone(),
        author: Some("DCC-MCP".to_owned()),
        version: Some(contract.version.clone()),
        body_shape: SwarmBodyShape::CustomSprite,
        palette,
        geometry: SwarmSkinGeometry::default(),
        particles,
        swarm_split: SwarmSplitPolicy::default(),
        motion: SwarmSkinMotion::default(),
        effects: SwarmSkinEffects::default(),
        sprites: Some(sprites),
        sprite_atlas: None,
        pet: SwarmSkinPet::default(),
        brand: SwarmSkinBrand::default(),
    })
}

/// Return bundled PNG bytes for the shared takeover cursor or any portrait variant.
#[must_use]
pub(crate) fn bundled_cursor_variant_bytes(path: &str) -> Option<&'static [u8]> {
    match path {
        "studio/cursors/variants/shared/takeover.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/shared/takeover.png"
        )),
        "studio/cursors/variants/portrait-l/idle.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-l/idle.png"
        )),
        "studio/cursors/variants/portrait-l/observe.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-l/observe.png"
        )),
        "studio/cursors/variants/portrait-l/click.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-l/click.png"
        )),
        "studio/cursors/variants/portrait-l/app.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-l/app.png"
        )),
        "studio/cursors/variants/portrait-l/done.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-l/done.png"
        )),
        "studio/cursors/variants/portrait-l/failed.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-l/failed.png"
        )),
        "studio/cursors/variants/portrait-x/idle.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-x/idle.png"
        )),
        "studio/cursors/variants/portrait-x/observe.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-x/observe.png"
        )),
        "studio/cursors/variants/portrait-x/click.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-x/click.png"
        )),
        "studio/cursors/variants/portrait-x/app.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-x/app.png"
        )),
        "studio/cursors/variants/portrait-x/done.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-x/done.png"
        )),
        "studio/cursors/variants/portrait-x/failed.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-x/failed.png"
        )),
        "studio/cursors/variants/portrait-tuanzi/idle.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-tuanzi/idle.png"
        )),
        "studio/cursors/variants/portrait-tuanzi/observe.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-tuanzi/observe.png"
        )),
        "studio/cursors/variants/portrait-tuanzi/click.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-tuanzi/click.png"
        )),
        "studio/cursors/variants/portrait-tuanzi/app.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-tuanzi/app.png"
        )),
        "studio/cursors/variants/portrait-tuanzi/done.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-tuanzi/done.png"
        )),
        "studio/cursors/variants/portrait-tuanzi/failed.png" => Some(include_bytes!(
            "../../../studio/cursors/variants/portrait-tuanzi/failed.png"
        )),
        _ => None,
    }
}

/// Resolve bundled PNG bytes for either a cursor variant asset or a reused
/// `studio/pets/<key>/<slot>.png` asset without duplicating embedded bytes.
#[cfg(any(windows, test))]
#[must_use]
pub(crate) fn bundled_asset_bytes(path: &str) -> Option<&'static [u8]> {
    if let Some(bytes) = bundled_cursor_variant_bytes(path) {
        return Some(bytes);
    }
    let rest = path
        .strip_prefix("studio/pets/")
        .or_else(|| path.strip_prefix("studio/specialists/"))?;
    let (pack_key, file_name) = rest.split_once('/')?;
    let slot = file_name.strip_suffix(".png")?;
    super::studio::Pack::find(pack_key)?.slot_png_bytes(slot)
}

/// Decode and SHA-256 verify a bundled cursor asset, returning `None` on any
/// missing, tampered, or corrupt input so callers fall back to the native pointer.
#[cfg(any(windows, test))]
#[must_use]
pub(crate) fn decode_verified_cursor_asset(asset: &ResolvedCursorAsset) -> Option<DecodedSprite> {
    let bytes = bundled_asset_bytes(&asset.path)?;
    CursorContract::verify_bytes(&asset.sha256, bytes).ok()?;
    decode_png_bytes(bytes, 256)
}

/// Decode, verify, and cache a bundled cursor sprite in-process so 60fps
/// rendering never re-decodes PNG bytes per frame.
#[cfg(any(windows, test))]
#[must_use]
pub(crate) fn cached_verified_cursor_sprite(
    asset: &ResolvedCursorAsset,
) -> Option<&'static DecodedSprite> {
    use std::collections::HashMap;
    use std::sync::Mutex;

    static CACHE: LazyLock<Mutex<HashMap<String, Option<&'static DecodedSprite>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    let key = format!("{}:{}", asset.path, asset.sha256);
    if let Ok(guard) = CACHE.lock()
        && let Some(cached) = guard.get(&key)
    {
        return *cached;
    }

    let decoded = decode_verified_cursor_asset(asset)
        .map(|sprite| -> &'static DecodedSprite { Box::leak(Box::new(sprite)) });
    if let Ok(mut guard) = CACHE.lock() {
        guard.insert(key, decoded);
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn daemon_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn bundled_contract_discovers_all_roles_and_verifies_every_sha256() {
        let contract = bundled_contract();
        assert_eq!(contract.schema_version, 1);
        assert_eq!(contract.logical_size, 32);
        assert_eq!(contract.logical_anchor, [4, 4]);
        assert_eq!(contract.roles.len(), 13);

        let studio_profiles = contract
            .roles
            .values()
            .filter(|r| r.kind == "studio_profile")
            .count();
        let portrait_variants = contract
            .roles
            .values()
            .filter(|r| r.is_portrait_variant())
            .count();
        assert_eq!(studio_profiles, 10);
        assert_eq!(portrait_variants, 3);

        // Verify shared takeover asset both from disk and bundled bytes.
        let root = daemon_root();
        let takeover_bytes = CursorContract::load_and_verify_from_root(
            &root,
            &contract.shared_assets.takeover.path,
            &contract.shared_assets.takeover.sha256,
        )
        .expect("takeover asset must verify");
        assert_eq!(
            bundled_cursor_variant_bytes(&contract.shared_assets.takeover.path),
            Some(takeover_bytes.as_slice())
        );

        // Verify every role's 16 state mappings and underlying PNG digests.
        for key in contract.role_keys() {
            for state in CursorState::ALL {
                let resolved = contract
                    .resolve_asset(key, state)
                    .unwrap_or_else(|| panic!("missing mapping for {key}.{state:?}"));
                let bytes = CursorContract::load_and_verify_from_root(
                    &root,
                    &resolved.path,
                    &resolved.sha256,
                )
                .unwrap_or_else(|e| panic!("asset verify failed for {key}.{state:?}: {e}"));
                assert!(!bytes.is_empty());
                if resolved.path.starts_with("studio/cursors/") {
                    let sprite = decode_verified_cursor_asset(&resolved)
                        .unwrap_or_else(|| panic!("decode failed for {key}.{state:?}"));
                    assert_eq!((sprite.width, sprite.height), (128, 128));
                }
            }
        }
    }

    #[test]
    fn hotspot_scaling_stays_anchored_at_nw_tip() {
        let contract = bundled_contract();
        assert_eq!(contract.hotspot_for_size(24), (3, 3));
        assert_eq!(contract.hotspot_for_size(32), (4, 4));
        assert_eq!(contract.hotspot_for_size(48), (6, 6));
        assert_eq!(contract.hotspot_for_size(64), (8, 8));
        assert_eq!(contract.hotspot_for_size(96), (12, 12));
        assert_eq!(contract.hotspot_for_size(128), (16, 16));
        let asset = contract
            .resolve_asset("portrait-l", CursorState::Idle)
            .expect("portrait-l idle");
        assert_eq!(asset.hotspot_for_size(32), (4, 4));
        assert_eq!(asset.hotspot_for_size(128), (16, 16));
        assert_eq!(scale_hotspot([4, 4], 0, 32), (0, 0));
    }

    #[test]
    fn runtime_state_mapping_preserves_honest_feedback_and_takeover() {
        // Takeover always overrides everything and hides the portrait.
        let takeover = CursorState::from_runtime(
            SwarmCursorTool::Click,
            SwarmCursorEffect::None,
            Some(SwarmCursorImpression::Click),
            true,
            true,
            true,
            true,
        );
        assert_eq!(takeover, CursorState::Takeover);
        assert!(takeover.hides_portrait());
        let asset = bundled_contract()
            .resolve_asset("portrait-l", takeover)
            .expect("takeover resolves");
        assert!(asset.hide_portrait);
        assert_eq!(asset.path, "studio/cursors/variants/shared/takeover.png");

        // Failure and done require explicit runtime truth.
        assert_eq!(
            CursorState::from_runtime(
                SwarmCursorTool::Pointer,
                SwarmCursorEffect::None,
                None,
                false,
                true,
                false,
                false
            ),
            CursorState::Done
        );
        assert_eq!(
            CursorState::from_runtime(
                SwarmCursorTool::Pointer,
                SwarmCursorEffect::None,
                None,
                false,
                true,
                true,
                false
            ),
            CursorState::Failed
        );

        // Reduced motion skips transient click pose while preserving semantic state.
        assert_eq!(
            CursorState::Click.effective(CursorState::Observe, 20, false),
            CursorState::Click
        );
        assert_eq!(
            CursorState::Click.effective(CursorState::Observe, 150, false),
            CursorState::Observe
        );
        assert_eq!(
            CursorState::Click.effective(CursorState::Observe, 20, true),
            CursorState::Observe
        );
        assert_eq!(
            CursorState::Takeover.effective(CursorState::Observe, 0, true),
            CursorState::Takeover
        );
    }

    #[test]
    fn dynamic_discovery_accepts_future_manifest_role_without_code_changes() {
        let mut raw: serde_json::Value =
            serde_json::from_str(BUNDLED_CONTRACT_JSON).expect("valid json");
        let template = raw["roles"]["portrait-l"].clone();
        raw["roles"]["future-buddy"] = template;
        raw["roles"]["future-buddy"]["id"] = serde_json::json!("voxy.future");
        raw["roles"]["future-buddy"]["name"] = serde_json::json!("Future Buddy");

        let parsed = CursorContract::from_json_str(&raw.to_string()).expect("future role valid");
        assert_eq!(parsed.roles.len(), 14);
        assert!(
            parsed
                .resolve_asset("future-buddy", CursorState::Observe)
                .is_some()
        );
    }

    #[test]
    fn validation_rejects_invalid_contracts_and_tampered_bytes() {
        // Unsupported schema version
        let mut bad: serde_json::Value =
            serde_json::from_str(BUNDLED_CONTRACT_JSON).expect("valid json");
        bad["schema_version"] = serde_json::json!(99);
        assert!(CursorContract::from_json_str(&bad.to_string()).is_err());

        // Path traversal
        let mut traversal: serde_json::Value =
            serde_json::from_str(BUNDLED_CONTRACT_JSON).expect("valid json");
        traversal["shared_assets"]["takeover"]["path"] =
            serde_json::json!("studio/cursors/../evil.png");
        assert!(CursorContract::from_json_str(&traversal.to_string()).is_err());

        // Out-of-bounds hotspot
        let mut bad_anchor: serde_json::Value =
            serde_json::from_str(BUNDLED_CONTRACT_JSON).expect("valid json");
        bad_anchor["logical_anchor"] = serde_json::json!([32, 4]);
        assert!(CursorContract::from_json_str(&bad_anchor.to_string()).is_err());

        // Tampered asset bytes fail SHA-256 verification and decode returns None.
        let mut asset = bundled_contract()
            .resolve_asset("portrait-x", CursorState::Idle)
            .expect("portrait-x idle");
        asset.sha256 = "0".repeat(64);
        assert!(decode_verified_cursor_asset(&asset).is_none());

        // Unknown role returns None (safe fallback to native pointer).
        assert!(
            bundled_contract()
                .resolve_asset("nonexistent-role", CursorState::Idle)
                .is_none()
        );
    }

    #[cfg(windows)]
    #[test]
    fn draw_contract_cursor_anchors_nw_hotspot_at_tip() {
        use super::super::canvas::Canvas;

        let asset = bundled_contract()
            .resolve_asset("portrait-l", CursorState::Takeover)
            .expect("takeover asset");
        let sprite = decode_verified_cursor_asset(&asset).expect("takeover PNG decodes");
        let mut pixels = vec![0u8; 64 * 64 * 4];
        let mut canvas = Canvas::new(64, 64, &mut pixels);
        let tip_x = 12.0;
        let tip_y = 14.0;
        canvas.draw_contract_cursor(
            sprite.width,
            sprite.height,
            &sprite.rgba,
            tip_x,
            tip_y,
            asset.logical_size,
            asset.logical_anchor,
            1.0,
            1.0,
        );
        // Bounds of drawn 32x32 cursor anchored at (4,4) -> top-left is (8, 10), bottom-right is (40, 42).
        let alpha_at = |x: usize, y: usize| pixels[(y * 64 + x) * 4 + 3];
        assert_eq!(
            alpha_at(2, 2),
            0,
            "pixels outside NW cursor bounds must stay transparent"
        );
        assert!(
            (8..20).any(|x| (10..22).any(|y| alpha_at(x, y) > 0)),
            "expected visible cursor pixels near anchored NW tip"
        );
    }

    #[test]
    fn advertised_cursor_skin_ids_load_and_validate_without_file_paths() {
        use super::super::config::load_skin_spec_with_paths;

        let contract = bundled_contract();
        for key in contract.role_keys() {
            let spec_id = format!("cursor:{key}");
            let skin = load_skin_spec_with_paths(&spec_id, &[], &[])
                .unwrap_or_else(|e| panic!("failed to load {spec_id}: {e}"));
            assert_eq!(skin.id, spec_id);
            assert_eq!(role_key_for_skin_id(&skin.id), Some(key));
            let sprites = skin.sprites.as_ref().expect("cursor skin has sprites");
            assert!(sprites.idle.is_some());
            assert!(sprites.look.is_some());
            assert!(sprites.work.is_some());
            assert!(sprites.happy.is_some());
            assert!(sprites.warn.is_some());

            // Must round-trip through SwarmSkinSpec::from_json_str (`skin validate`).
            let json = serde_json::to_string(&skin).expect("serialize cursor skin");
            let parsed = SwarmSkinSpec::from_json_str(&json).expect("validate cursor skin json");
            assert_eq!(parsed.id, spec_id);
        }

        // Unknown cursor:<role> must fail closed with a clear contract error.
        let err = load_skin_spec_with_paths("cursor:nonexistent-role", &[], &[])
            .expect_err("unknown cursor role must fail");
        assert!(
            err.contains("unknown cursor contract role"),
            "unexpected error: {err}"
        );
        assert_eq!(role_key_for_skin_id("cursor:nonexistent-role"), None);
    }

    #[test]
    fn cached_sprite_loader_covers_portrait_and_studio_profile_roles() {
        let contract = bundled_contract();
        for (role_key, state) in [
            ("portrait-l", CursorState::Idle),
            ("portrait-x", CursorState::Click),
            ("classic", CursorState::Observe),
            ("portrait-tuanzi", CursorState::Takeover),
        ] {
            let asset = contract
                .resolve_asset(role_key, state)
                .expect("asset resolves");
            let sprite = cached_verified_cursor_sprite(&asset)
                .unwrap_or_else(|| panic!("expected cached sprite for {role_key}.{state:?}"));
            assert!(sprite.width > 0 && sprite.height > 0);
            // Calling again hits the exact same cached &'static DecodedSprite.
            let second = cached_verified_cursor_sprite(&asset).expect("cache hit");
            assert!(std::ptr::eq(sprite, second));
        }

        // Tampered digest must return None.
        let mut tampered = contract
            .resolve_asset("classic", CursorState::Idle)
            .expect("classic idle");
        tampered.sha256 = "f".repeat(64);
        assert!(cached_verified_cursor_sprite(&tampered).is_none());
    }
}
