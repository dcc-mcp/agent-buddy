//! Windows DCC Buddy motion pack. Only the presentation planner can select a body.
//! Decoding is shared by all windows and never runs on a paint thread.
use super::{BodyForm, persona::Pose, sprites::DecodedSprite};
use agent_buddy_protocol::ToolKind;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
#[cfg(windows)]
use std::{
    io::BufReader,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub(super) const CELL: u32 = 128;
const COLUMNS: u32 = 12;
const ROWS: u32 = 10;
const FRAMES: u32 = COLUMNS * ROWS;
pub(super) const HZ: u32 = 60;
const CAPACITY: usize = 4;
/// Production resident sheet capacity: holds all 10 clips of the active actor
/// (`idle`, `thinking`, `searching`, `executing`, `waiting`, `speaking`,
/// `success`, `failed`, `mcp`, `cua`) without evicting & popping during a session.
#[cfg(windows)]
const RESIDENT_CAPACITY: usize = 10;
const MAX_BYTES: u64 = 9 * 1024 * 1024;

static READY_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    profile: &'static str,
    clip: &'static str,
}

impl Key {
    fn new(profile: &'static str, form: BodyForm) -> Option<Self> {
        if !matches!(profile, "classic" | "fold" | "chick") {
            return None;
        }
        let clip = match form {
            BodyForm::Skin => return None,
            BodyForm::Partner(ToolKind::Mcp) => "mcp",
            BodyForm::Partner(ToolKind::Cua) => "cua",
            BodyForm::Portrait(pose) => match pose {
                Pose::Neutral | Pose::Blink => "idle",
                Pose::Thinking => "thinking",
                Pose::Searching => "searching",
                Pose::Executing => "executing",
                Pose::Waiting => "waiting",
                Pose::Success => "success",
                Pose::Failed => "failed",
                Pose::Speaking => "speaking",
            },
        };
        Some(Self { profile, clip })
    }

    fn origin(self, age: Duration) -> [u32; 2] {
        let tick = age.as_nanos() * u128::from(HZ) / 1_000_000_000;
        let index = if matches!(self.clip, "success" | "failed") {
            tick.min(u128::from(FRAMES - 1))
        } else {
            tick % u128::from(FRAMES)
        } as u32;
        [index % COLUMNS * CELL, index / COLUMNS * CELL]
    }
}

#[cfg(windows)]
pub(super) struct Frame {
    pub sheet: Arc<DecodedSprite>,
    pub origin: [u32; 2],
}

#[cfg(windows)]
static GLOBAL_CACHE: LazyLock<Option<Cache>> =
    LazyLock::new(|| Cache::start_with_capacity(RESIDENT_CAPACITY, load));

#[cfg(windows)]
pub(super) fn ready_generation() -> u64 {
    READY_GENERATION.load(Ordering::Acquire)
}

/// Non-blocking async pre-warm of the active profile's primary motion clips on the
/// background decoder thread so initial idle/thinking/executing transitions never hitch.
#[cfg(windows)]
pub(super) fn prewarm(profile: &'static str) {
    let Some(cache) = GLOBAL_CACHE.as_ref() else {
        return;
    };
    for form in [
        BodyForm::Portrait(Pose::Neutral),
        BodyForm::Portrait(Pose::Thinking),
        BodyForm::Portrait(Pose::Executing),
    ] {
        if let Some(key) = Key::new(profile, form) {
            let _ = cache.get(key);
        }
    }
}

#[cfg(windows)]
pub(super) fn sample(profile: &'static str, form: BodyForm, age: Duration) -> Option<Frame> {
    let key = Key::new(profile, form)?;
    let sheet = GLOBAL_CACHE.as_ref()?.get(key)?;
    Some(Frame {
        sheet,
        origin: key.origin(age),
    })
}

// Keep pre-existing local RGBA8 PNG packs usable as a fallback.
fn decode(input: impl Read) -> Option<DecodedSprite> {
    let mut reader = png::Decoder::new(input.take(MAX_BYTES)).read_info().ok()?;
    let info = reader.info();
    let (width, height) = (CELL * COLUMNS, CELL * ROWS);
    if (info.width, info.height) != (width, height)
        || info.animation_control.is_some()
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return None;
    }
    let mut rgba = vec![0; (width * height * 4) as usize];
    reader.next_frame(&mut rgba).ok()?;
    reader.finish().ok()?;
    Some(DecodedSprite {
        width,
        height,
        rgba,
    })
}

#[cfg(windows)]
fn root() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DCC_BUDDY_MOTION_DIR").filter(|s| !s.is_empty()) {
        return Some(path.into());
    }
    Some(
        std::env::current_exe()
            .ok()?
            .parent()?
            .join("dcc-buddy-motion"),
    )
}

#[cfg(windows)]
fn load(key: Key) -> Option<DecodedSprite> {
    load_from(&root()?, key)
}

#[cfg(windows)]
fn load_from(root: &Path, key: Key) -> Option<DecodedSprite> {
    let stem = root.join(key.profile).join(key.clip);
    load_webp(&stem.with_extension("webp"), key, *super::chick::ACTIVE)
        .or_else(|| load_file(&stem.with_extension("png")))
}

#[cfg(windows)]
fn reviewed_chick_clip(key: Key, bytes: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    // Use the embedded pin, never a manifest supplied by a custom pack.
    static MANIFEST: LazyLock<serde_json::Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../studio/portraits/motion/manifest.json"
        ))
        .expect("bundled Studio motion manifest")
    });
    key.profile == "chick"
        && MANIFEST["actors"]["chick"][key.clip]["sha256"] == format!("{:x}", Sha256::digest(bytes))
}

#[cfg(windows)]
fn load_webp(path: &Path, key: Key, active: bool) -> Option<DecodedSprite> {
    // Keep decoder I/O bounded even if the deployed file changes under us.
    const LIMIT: u64 = 3 * 1024 * 1024;
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != meta.len() {
        return None;
    }
    let fit = active && reviewed_chick_clip(key, &bytes);
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (width, height) = decoder.dimensions();
    if (width, height) != (CELL * COLUMNS, CELL * ROWS)
        || decoder.is_animated()
        || !decoder.has_alpha()
    {
        return None;
    }
    decoder.set_memory_limit(32 * 1024 * 1024);
    let mut rgba = vec![0; (width * height * 4) as usize];
    decoder.read_image(&mut rgba).ok()?;
    let mut sheet = DecodedSprite {
        width,
        height,
        rgba,
    };
    if fit {
        use super::chick::Shape;
        let shape = match key.clip {
            "mcp" | "cua" => Shape::Duck,
            _ => Shape::Portrait,
        };
        shape.fit(&mut sheet, CELL as usize);
    }
    Some(sheet)
}

#[cfg(windows)]
fn load_file(path: &Path) -> Option<DecodedSprite> {
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    decode(BufReader::new(file))
}

#[derive(Default)]
struct Entries {
    ready: VecDeque<(Key, Arc<DecodedSprite>, Instant)>,
    pending: Vec<Key>,
    // The closed set of profiles and clips bounds negative entries to 30.
    missing: Vec<Key>,
}

struct Cache {
    capacity: usize,
    queue: mpsc::SyncSender<Key>,
    entries: Arc<Mutex<Entries>>,
}

impl Cache {
    #[cfg_attr(not(test), allow(dead_code))]
    fn start(loader: impl Fn(Key) -> Option<DecodedSprite> + Send + 'static) -> Option<Self> {
        Self::start_with_capacity(CAPACITY, loader)
    }

    fn start_with_capacity(
        capacity: usize,
        loader: impl Fn(Key) -> Option<DecodedSprite> + Send + 'static,
    ) -> Option<Self> {
        let cap = capacity.max(1);
        let (queue, requests) = mpsc::sync_channel(cap);
        let entries = Arc::new(Mutex::new(Entries::default()));
        let shared = entries.clone();
        std::thread::Builder::new()
            .name("dcc-buddy-motion".into())
            .spawn(move || {
                while let Ok(key) = requests.recv() {
                    let decoded = loader(key).map(Arc::new);
                    let Ok(mut state) = shared.lock() else { break };
                    state.pending.retain(|k| *k != key);
                    if let Some(sheet) = decoded {
                        state.ready.push_back((key, sheet, Instant::now()));
                        let evicted = if state.ready.len() > cap {
                            state.ready.pop_front()
                        } else {
                            None
                        };
                        drop(state);
                        READY_GENERATION.fetch_add(1, Ordering::Release);
                        drop(evicted);
                    } else {
                        state.missing.push(key);
                    }
                }
            })
            .ok()?;
        Some(Self {
            capacity: cap,
            queue,
            entries,
        })
    }

    fn get(&self, key: Key) -> Option<Arc<DecodedSprite>> {
        // The lock covers only small lists. No filesystem, decode, large
        // allocation or eviction destructor runs in the critical section.
        let mut state = self.entries.lock().ok()?;
        if let Some(index) = state.ready.iter().position(|entry| entry.0 == key) {
            let (_, sheet, _) = state.ready.remove(index)?;
            state.ready.push_back((key, sheet.clone(), Instant::now()));
            return Some(sheet);
        }
        // Don't continuously evict and re-decode live clips under contention.
        let busy = state.ready.len() == self.capacity
            && state.ready.front()?.2.elapsed() < Duration::from_millis(100);
        if !busy
            && !state.pending.contains(&key)
            && !state.missing.contains(&key)
            && self.queue.try_send(key).is_ok()
        {
            state.pending.push(key);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BodyForm::{Partner, Portrait};

    #[test]
    #[cfg(windows)]
    fn bundled_webp_is_usable_without_external_decoders() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("studio/portraits/motion");
        let key = Key::new("classic", Portrait(Pose::Neutral)).unwrap();
        let sheet = load_from(&root, key).unwrap();
        assert_eq!((sheet.width, sheet.height), (1536, 1280));
        assert_eq!(sheet.rgba.len(), 120 * 128 * 128 * 4);
        assert!(
            sheet
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] == 0)
        );
        assert!(
            sheet
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] == 255)
        );
        assert!(load_webp(&root.join("manifest.json"), key, true).is_none());
    }

    #[test]
    #[cfg(windows)]
    fn active_only_fits_the_reviewed_chick_bytes_for_that_clip() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("studio/portraits/motion");
        for clip in ["idle", "cua", "mcp"] {
            let key = Key {
                profile: "chick",
                clip,
            };
            let path = root.join(key.profile).join(clip).with_extension("webp");
            let mut bytes = std::fs::read(&path).unwrap();
            assert!(reviewed_chick_clip(key, &bytes));
            bytes[100] ^= 1;
            assert!(!reviewed_chick_clip(key, &bytes));
            let base = load_webp(&path, key, false).unwrap();
            let fit = load_webp(&path, key, true).unwrap();
            let other = Key {
                profile: "classic",
                clip,
            };
            assert!(load_webp(&path, other, true).unwrap().rgba == base.rgba);
            for row in 0..ROWS as usize {
                let start = row * 128 * 1536 * 4;
                let head = start..start + 69 * 1536 * 4;
                assert!(base.rgba[head.clone()] == fit.rgba[head]);
                let waist = start + 98 * 1536 * 4..start + 123 * 1536 * 4;
                assert!(base.rgba[waist.clone()] != fit.rgba[waist]);
            }
        }
    }

    #[test]
    fn only_personal_forms_select_a_clip() {
        for profile in ["classic", "fold", "chick"] {
            assert_eq!(Key::new(profile, BodyForm::Skin), None);
            for (form, clip) in [
                (Portrait(Pose::Neutral), "idle"),
                (Portrait(Pose::Blink), "idle"),
                (Portrait(Pose::Thinking), "thinking"),
                (Portrait(Pose::Searching), "searching"),
                (Portrait(Pose::Executing), "executing"),
                (Portrait(Pose::Waiting), "waiting"),
                (Portrait(Pose::Speaking), "speaking"),
                (Portrait(Pose::Success), "success"),
                (Portrait(Pose::Failed), "failed"),
                (Partner(ToolKind::Mcp), "mcp"),
                (Partner(ToolKind::Cua), "cua"),
            ] {
                assert_eq!(Key::new(profile, form), Some(Key { profile, clip }));
            }
        }
        for pack in super::super::studio::PACKS.iter().skip(3) {
            assert!(Key::new(pack.key, Partner(ToolKind::Cua)).is_none());
        }
    }

    #[test]
    fn time_selects_all_120_cells_and_results_hold_the_last() {
        for form in [
            Portrait(Pose::Neutral),
            Partner(ToolKind::Mcp),
            Partner(ToolKind::Cua),
            Portrait(Pose::Success),
            Portrait(Pose::Failed),
        ] {
            let key = Key::new("fold", form).unwrap();
            for i in 0..120u32 {
                let start = (u64::from(i) * 1_000_000_000).div_ceil(60);
                assert_eq!(
                    key.origin(Duration::from_nanos(start)),
                    [i % 12 * 128, i / 12 * 128]
                );
            }
            let end = [11 * 128, 9 * 128];
            assert_eq!(key.origin(Duration::from_millis(1999)), end);
            let once = matches!(form, Portrait(Pose::Success | Pose::Failed));
            assert_eq!(
                key.origin(Duration::from_secs(2)),
                if once { end } else { [0, 0] }
            );
            assert_eq!(
                key.origin(Duration::from_millis(6200)),
                if once { end } else { [0, 128] }
            );
        }
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![123; (width * height * 4) as usize])
            .unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn decoder_checks_dimensions_and_rejects_corruption() {
        assert!(decode(&b"not an atlas"[..]).is_none());
        assert!(decode(png(128, 128).as_slice()).is_none());
        let bytes = png(1536, 1280);
        assert!(decode(&bytes[..bytes.len() / 2]).is_none());
        let sheet = decode(bytes.as_slice()).unwrap();
        assert_eq!(sheet.rgba.len(), 120 * 128 * 128 * 4);
        assert_eq!(sheet.rgba.last(), Some(&123));
    }

    #[test]
    fn requests_coalesce_and_the_worker_bounds_resident_sheets() {
        let (sent, calls) = mpsc::channel();
        let main = std::thread::current().id();
        let cache = Cache::start(move |key| {
            assert_ne!(main, std::thread::current().id());
            sent.send(key).unwrap();
            (key.clip != "failed").then(|| DecodedSprite {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            })
        })
        .unwrap();
        let wait = |key| {
            assert_eq!(calls.recv_timeout(Duration::from_secs(5)).unwrap(), key);
            let until = Instant::now() + Duration::from_secs(5);
            while cache.entries.lock().unwrap().pending.contains(&key) {
                assert!(Instant::now() < until);
                std::thread::yield_now();
            }
        };
        let missing = Key::new("classic", Portrait(Pose::Failed)).unwrap();
        for _ in 0..10 {
            assert!(cache.get(missing).is_none());
        }
        wait(missing);
        assert!(cache.get(missing).is_none());
        for pose in [
            Pose::Neutral,
            Pose::Executing,
            Pose::Speaking,
            Pose::Thinking,
            Pose::Waiting,
        ] {
            let key = Key::new("classic", Portrait(pose)).unwrap();
            assert!(cache.get(key).is_none());
            wait(key);
            let first = cache.get(key).unwrap();
            assert!(Arc::ptr_eq(&first, &cache.get(key).unwrap()));
            for entry in &mut cache.entries.lock().unwrap().ready {
                entry.2 -= Duration::from_secs(1);
            }
        }
        let state = cache.entries.lock().unwrap();
        assert_eq!(state.ready.len(), CAPACITY);
        assert_eq!(state.ready.front().unwrap().0.clip, "executing");
        assert_eq!(state.missing, [missing]);
        assert!(calls.try_recv().is_err());
    }
}
