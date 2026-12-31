//! Portable Studio presets. Only the bundled skin definitions opt into role casting.
//! The protocol, arbitrary user sprites and legacy vector skins stay independent.
use std::sync::LazyLock;

use agent_buddy_protocol::skin::{SwarmCelebrateAnimation, SwarmIdleAnimation, SwarmSkinSpec};
use base64::{Engine as _, engine::general_purpose::STANDARD};

#[cfg(any(windows, test))]
use {
    super::chick::{self, Shape},
    super::persona::{PortraitSample, Pose},
    super::sprites::DecodedSprite,
    agent_buddy_protocol::skin::SwarmGoopMood,
    std::sync::OnceLock,
};

#[derive(Debug)]
pub(super) struct Pack {
    pub key: &'static str,
    pub skin: SwarmSkinSpec,
    #[cfg(any(windows, test))]
    png: [&'static [u8]; 5],
    #[cfg(any(windows, test))]
    frames: OnceLock<[Option<DecodedSprite>; 5]>,
}

macro_rules! pack {
    ($key:literal) => {{
        Pack::new(
            $key,
            include_str!(concat!(
                "../../../studio/pets/",
                $key,
                "/",
                $key,
                ".skin.json"
            )),
            [
                include_bytes!(concat!("../../../studio/pets/", $key, "/idle.png")),
                include_bytes!(concat!("../../../studio/pets/", $key, "/look.png")),
                include_bytes!(concat!("../../../studio/pets/", $key, "/work.png")),
                include_bytes!(concat!("../../../studio/pets/", $key, "/happy.png")),
                include_bytes!(concat!("../../../studio/pets/", $key, "/warn.png")),
            ],
        )
    }};
}

pub(super) static PACKS: LazyLock<[Pack; 10]> = LazyLock::new(|| {
    [
        pack!("classic"),
        pack!("fold"),
        pack!("chick"),
        pack!("model"),
        pack!("rig"),
        pack!("skin"),
        pack!("anim"),
        pack!("param"),
        pack!("lookdev"),
        pack!("code"),
    ]
});

impl Pack {
    fn new(key: &'static str, manifest: &str, png: [&'static [u8]; 5]) -> Self {
        let mut skin = SwarmSkinSpec::from_json_str(manifest).expect("valid bundled Studio skin");
        let sprites = skin.sprites.as_mut().expect("Studio sprite slots");
        // Keep 'skin show' portable. No runtime path lookup or extraction is needed.
        for (slot, bytes) in [
            &mut sprites.idle,
            &mut sprites.look,
            &mut sprites.work,
            &mut sprites.happy,
            &mut sprites.warn,
        ]
        .into_iter()
        .zip(png)
        {
            *slot = Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)));
        }
        // The art already includes each character's silhouette, props and headpiece.
        sprites.accent_ring = false;
        skin.particles.count = 0;
        match key {
            "fold" => {
                skin.motion.idle_animation = SwarmIdleAnimation::Figure8Float;
                skin.motion.celebrate_animation = SwarmCelebrateAnimation::SparkleRise;
            }
            "chick" => {
                skin.motion.idle_animation = SwarmIdleAnimation::BouncyHop;
                skin.motion.celebrate_animation = SwarmCelebrateAnimation::RingBurst;
            }
            _ => skin.motion.idle_animation = SwarmIdleAnimation::GentleBob,
        }
        Self {
            key,
            skin,
            #[cfg(any(windows, test))]
            png,
            #[cfg(any(windows, test))]
            frames: OnceLock::new(),
        }
    }

    pub fn find(name: &str) -> Option<&'static Self> {
        let name = name.trim().to_ascii_lowercase();
        let key = name.strip_prefix("voxy:").unwrap_or(&name);
        PACKS.iter().find(|p| {
            p.key == key || p.skin.id == name || p.skin.id.strip_prefix("dcc-mcp.") == Some(&name)
        })
    }
}

pub(super) fn default_skin(profile: Option<&str>) -> SwarmSkinSpec {
    // An unrecognized legacy profile used to select the vector cube. Respect it.
    Pack::find(profile.unwrap_or("classic"))
        .map(|p| p.skin.clone())
        .unwrap_or_else(SwarmSkinSpec::voxy_default)
}

/// Preflight only matching Studio lead packs. A corrupt neutral image falls
/// back to the existing pet, while missing expressions can use neutral.
pub(super) fn portrait_available(skin: &SwarmSkinSpec) -> bool {
    #[cfg(any(windows, test))]
    {
        // Prewarm only the selected portrait, outside the animation loop.
        let Some(pack) = PACKS.iter().find(|p| p.skin == *skin && p.casts_team()) else {
            return false;
        };
        for pose in Pose::ALL {
            pack.portrait(pose);
        }
        pack.portrait(Pose::Neutral).is_some()
    }
    #[cfg(not(any(windows, test)))]
    {
        let _ = skin;
        false
    }
}

#[cfg(any(windows, test))]
impl Pack {
    pub(super) fn slot_png_bytes(&self, slot: &str) -> Option<&'static [u8]> {
        let idx = match slot {
            "idle" => 0,
            "look" => 1,
            "work" => 2,
            "happy" => 3,
            "warn" => 4,
            _ => return None,
        };
        Some(self.png[idx])
    }

    pub fn portrait(&self, pose: Pose) -> Option<&'static DecodedSprite> {
        macro_rules! frame {
            ($key:literal, $suffix:literal) => {{
                static IMAGE: OnceLock<Option<DecodedSprite>> = OnceLock::new();
                IMAGE
                    .get_or_init(|| {
                        let png = include_bytes!(concat!(
                            "../../../studio/portraits/",
                            $key,
                            $suffix,
                            ".png"
                        ));
                        chick::still($key, Shape::Portrait, png)
                    })
                    .as_ref()
            }};
        }
        macro_rules! expressions {
            ($key:literal) => {
                match pose {
                    Pose::Neutral => frame!($key, ""),
                    Pose::Thinking => frame!($key, "-thinking"),
                    Pose::Searching => frame!($key, "-searching"),
                    Pose::Executing => frame!($key, "-executing"),
                    Pose::Waiting => frame!($key, "-waiting"),
                    Pose::Success => frame!($key, "-success"),
                    Pose::Failed => frame!($key, "-failed"),
                    Pose::Speaking => frame!($key, "-speaking"),
                    Pose::Blink => frame!($key, "-blink"),
                }
            };
        }
        match self.key {
            "classic" => expressions!("classic"),
            "fold" => expressions!("fold"),
            "chick" => expressions!("chick"),
            _ => None,
        }
    }

    pub fn sample_portrait(&self, pose: Pose, age: f32, reduced: bool) -> PortraitSample {
        let tempo = match self.key {
            "fold" => 0.88,
            "chick" => 1.14,
            _ => 1.0,
        };
        pose.sample(age, tempo, self.work_beat(age), reduced)
    }

    pub fn body_for(&self, role: Option<&str>, form: super::BodyForm) -> &Self {
        match form {
            super::BodyForm::Skin => self.for_role(role),
            super::BodyForm::Portrait(_) | super::BodyForm::Partner(_) => self,
        }
    }

    fn casts_team(&self) -> bool {
        matches!(self.key, "classic" | "fold" | "chick")
    }

    /// Decode once per process, outside the paint loop. Compare the complete definition
    /// at load time so a user pack with the same id can supply different art or motion.
    pub fn prepare(skin: &SwarmSkinSpec) -> Option<&'static Self> {
        skin.sprites.as_ref()?;
        let selected = PACKS.iter().find(|p| p.skin == *skin)?;
        for p in PACKS
            .iter()
            .filter(|p| p.key == selected.key || (selected.casts_team() && !p.casts_team()))
        {
            p.frames
                .get_or_init(|| p.png.map(|bytes| chick::still(p.key, Shape::Duck, bytes)));
        }
        Some(selected)
    }

    pub fn for_role(&self, role: Option<&str>) -> &Self {
        if self.casts_team()
            && let Some(role) = role
            && let Some(p) = PACKS.iter().find(|p| !p.casts_team() && p.key == role)
        {
            return p;
        }
        self
    }

    pub fn frame(&self, mood: SwarmGoopMood) -> Option<&DecodedSprite> {
        let frames = self.frames.get()?;
        let index = super::sprites::pose_slot(mood);
        frames[index].as_ref().or(frames[0].as_ref())
    }

    /// Small offsets in body radii. L taps keys in pairs, X sketches an arc,
    /// C nods along to review. Specialists keep the underlying tool motion.
    pub fn work_beat(&self, seconds: f32) -> [f32; 2] {
        let t = seconds * std::f32::consts::TAU;
        match self.key {
            "classic" => {
                let tap = (t * 1.6).sin();
                [tap * 0.035, tap.powi(6) * 0.085]
            }
            "fold" => [(t * 0.8).sin() * 0.095, (t * 1.6).cos() * 0.055],
            "chick" => [0.0, t.sin().max(0.0).powi(2) * 0.12],
            _ => [0.0, 0.0],
        }
    }
}

/// A glance, an expressive pose, then the live status again. Only select a
/// bitmap here. Badges, progress, signals and the reducer keep the real mood.
#[cfg(any(windows, test))]
pub(super) fn gesture_pose(
    mood: SwarmGoopMood,
    gesture: Option<agent_buddy_protocol::BuddyGesture>,
    phase: f32,
) -> SwarmGoopMood {
    use SwarmGoopMood::*;
    use agent_buddy_protocol::BuddyGesture::*;
    let Some(gesture) = gesture else { return mood };
    if matches!(mood, Warn | Happy) || phase >= 0.88 {
        return mood;
    }
    match gesture {
        Sleep | Yawn => Idle,
        Oops | Shake => Warn,
        _ if phase < 0.14 => Look,
        Wave | Cheer | Love | Jump | Spin | Wake | Nod => Happy,
        Code | Click | Tweak | Keyframe | Build | Clean | Delete | Run | Dash | Queue => Work,
        Search | Think | Read | Attention | Shrug | Brake | Stretch | Bow | Takeover | Capture
        | Verify | Pause => Look,
        Resume => Happy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::NativeOverlayRenderer;
    use agent_buddy_protocol::skin::{SwarmBodyShape, SwarmGoopMood::*};
    use agent_buddy_protocol::{BuddyGesture, BuddyRole, BuddyStatus, SessionSnapshot};

    #[test]
    fn studio_packs_match_the_design_and_decode_all_fifty_frames() {
        let design: serde_json::Value =
            serde_json::from_str(include_str!("../../../studio/system.json")).unwrap();
        let profiles = design["profiles"].as_object().unwrap();
        assert_eq!(profiles.len(), PACKS.len());
        for pack in PACKS.iter() {
            let meta = &profiles[pack.key];
            let skin = &pack.skin;
            assert_eq!(skin.id, format!("dcc-mcp.{}", meta["id"].as_str().unwrap()));
            assert_eq!(skin.version.as_deref(), design["version"].as_str());
            assert!(skin.name.contains(meta["pet"].as_str().unwrap()));
            assert_eq!(skin.body_shape, SwarmBodyShape::CustomSprite);
            assert_eq!(pack.casts_team(), meta.get("role").is_none());
            assert_eq!(Pack::find(&skin.id).unwrap().key, pack.key);
            let selected = Pack::prepare(&skin.clone().normalized()).unwrap();
            for frame in selected.frames.get().unwrap() {
                let image = frame.as_ref().expect("valid PNG, no fallback");
                assert_eq!((image.width, image.height), (256, 256));
                let (pixels, remainder) = image.rgba.as_chunks::<4>();
                assert!(remainder.is_empty());
                assert!(pixels.iter().any(|px| px[3] == 0));
                assert!(pixels.iter().any(|px| px[3] == 255));
            }
        }
    }

    #[test]
    fn chick_fit_only_changes_the_lower_part_of_embedded_stills() {
        use super::super::sprites::decode_png_bytes;
        let check = |image: &DecodedSprite, bytes: &[u8], active: bool| {
            let original = decode_png_bytes(bytes, 256).unwrap();
            let head = 256 * 136 * 4;
            assert!(image.rgba[..head] == original.rgba[..head]);
            assert_eq!(image.rgba != original.rgba, active);
        };
        for pack in PACKS.iter() {
            let selected = Pack::prepare(&pack.skin).unwrap();
            let fit = pack.key == "chick" && *chick::ACTIVE;
            for (frame, bytes) in selected.frames.get().unwrap().iter().zip(pack.png) {
                check(frame.as_ref().unwrap(), bytes, fit);
            }
        }
        let c = Pack::find("chick").unwrap();
        check(
            c.portrait(Pose::Neutral).unwrap(),
            include_bytes!("../../../studio/portraits/chick.png"),
            *chick::ACTIVE,
        );
        let mut custom = c.skin.clone();
        custom.sprites.as_mut().unwrap().scale = 0.9;
        assert!(Pack::prepare(&custom).is_none());
    }

    #[test]
    fn studio_roles_and_status_art_follow_native_events() {
        let design: serde_json::Value =
            serde_json::from_str(include_str!("../../../studio/system.json")).unwrap();
        let lead = Pack::prepare(&default_skin(None)).unwrap();
        assert_eq!(lead.key, "classic");
        for role in BuddyRole::ALL {
            for status in BuddyStatus::ALL {
                let session = SessionSnapshot {
                    session: "studio".into(),
                    label: "Studio".into(),
                    role,
                    status,
                    parent: None,
                    dcc_type: None,
                    detail: None,
                    progress: None,
                    orav_phase: None,
                    orav_ok: None,
                    active_interaction: None,
                    expression: None,
                    target: None,
                    spawned_at_ms: 0,
                    updated_at_ms: 0,
                };
                let event = NativeOverlayRenderer::session_to_cursor_event(&session, 0);
                let pack = lead.for_role(event.role.as_deref());
                assert_eq!(
                    pack.key,
                    if role == BuddyRole::Lead {
                        "classic"
                    } else {
                        role.as_str()
                    }
                );
                let art = if status == BuddyStatus::Waiting {
                    "look"
                } else {
                    design["statusArt"][status.as_str()].as_str().unwrap()
                };
                let expected: SwarmGoopMood = serde_json::from_value(art.into()).unwrap();
                assert!(std::ptr::eq(
                    pack.frame(event.mood.unwrap()).unwrap(),
                    pack.frame(expected).unwrap()
                ));
            }
        }
    }

    #[test]
    fn studio_switch_and_gesture_leave_terminal_and_explicit_skins_alone() {
        let x = Pack::prepare(&default_skin(Some("fold"))).unwrap();
        assert_eq!(x.for_role(Some("lead")).key, "fold");
        let anim = x.for_role(Some("anim"));
        assert_eq!(anim.for_role(Some("model")).key, "anim");
        let mut custom = x.skin.clone();
        custom.pet.gestures = false;
        assert!(Pack::prepare(&custom).is_none());
        assert!(Pack::prepare(&default_skin(Some("legacy"))).is_none());
        for p in PACKS.iter().filter(|p| p.casts_team()) {
            assert_ne!(p.work_beat(0.0), p.work_beat(0.25));
            assert!(p.work_beat(0.25).iter().all(|delta| delta.abs() <= 0.12));
        }
        for gesture in BuddyGesture::ALL {
            assert_eq!(gesture_pose(Happy, Some(gesture), 0.5), Happy);
            assert_eq!(gesture_pose(Warn, Some(gesture), 0.5), Warn);
            assert_eq!(gesture_pose(Idle, Some(gesture), 1.0), Idle);
        }
        assert_eq!(gesture_pose(Idle, Some(BuddyGesture::Code), 0.05), Look);
        assert_eq!(gesture_pose(Idle, Some(BuddyGesture::Code), 0.5), Work);
        assert_eq!(gesture_pose(Idle, None, 0.5), Idle);
    }
}
