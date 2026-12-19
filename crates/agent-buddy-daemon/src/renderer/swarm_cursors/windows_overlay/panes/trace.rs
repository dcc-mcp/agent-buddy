//! Opt-in, bounded first-party diagnostics for DCC Buddy presentations.
//! Records only our own premultiplied BGRA patches. Never reads desktop pixels.
use super::*;
use std::{
    fs::OpenOptions,
    io::Write,
    sync::mpsc::{SyncSender, sync_channel},
    time::Instant,
};

pub(super) struct Trace {
    tx: Option<SyncSender<Vec<u8>>>,
    writer: Option<std::thread::JoinHandle<(u64, bool)>>,
    pub(super) review_scan: bool,
    attempted: u64,
    last: Option<Instant>,
    visible: bool,
    dropped: u32,
    previous: Vec<Option<PresentedPatch>>,
    previous_count: usize,
    gate: Option<std::path::PathBuf>,
    timing: std::io::BufWriter<std::fs::File>,
    evidence: std::io::BufWriter<std::fs::File>,
    evidence_left: usize,
    epoch: Instant,
    budget: usize,
    sidecars_ok: bool,
}

fn patch_due(elapsed: Option<Duration>, review_scan: bool, confirmed: bool) -> bool {
    (review_scan && confirmed) || elapsed.is_none_or(|d| d >= Duration::from_millis(48))
}

#[test]
fn scan_review_keeps_confirmed_submissions_between_normal_patch_ticks() {
    let elapsed = Some(Duration::from_millis(33));
    assert!(patch_due(elapsed, true, true));
    assert!(!patch_due(elapsed, false, true));
    assert!(!patch_due(elapsed, true, false));
    assert!(patch_due(Some(Duration::from_millis(48)), false, false));
    assert!(patch_due(None, false, false));
}

// Roll back only files we created, after their handles have been dropped.
#[derive(Default)]
struct PendingFiles(Vec<std::path::PathBuf>);

impl PendingFiles {
    fn create(&mut self, path: std::path::PathBuf) -> Option<std::fs::File> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .ok()?;
        self.0.push(path);
        Some(file)
    }
}

impl Drop for PendingFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Trace {
    pub(super) fn open(
        review: Option<WindowReview>,
        hwnd: u64,
        env: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> Option<Self> {
        review?;
        let root = std::path::PathBuf::from(env("DCC_BUDDY_TRACE_DIR")?);
        if hwnd == 0 || !root.is_absolute() {
            return None;
        }
        let path = root.join(format!("buddy-{hwnd}-{}.bgr.gz", crate::ipc::now_ms()));
        let gate = env("DCC_BUDDY_TRACE_START").map(std::path::PathBuf::from);
        Self::open_at(path, gate)
    }

    fn open_at(path: std::path::PathBuf, gate: Option<std::path::PathBuf>) -> Option<Self> {
        let mut pending = PendingFiles::default();
        let timing = pending.create(path.with_extension("csv"))?;
        let evidence = pending.create(path.with_extension("scan.log"))?;
        let file = pending.create(path)?;
        let (tx, rx) = sync_channel::<Vec<u8>>(5);
        let writer = std::thread::Builder::new()
            .name("buddy-trace".into())
            .spawn(move || {
                // Bound on-disk usage, not the number of invisible pixels
                // in a sparse patch. File compression stays off the UI thread.
                let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
                let mut left = 1024u64 * 1024 * 512;
                let mut written = 0u64;
                for packet in rx {
                    if packet.len() as u64 > left || file.write_all(&packet).is_err() {
                        break;
                    }
                    written += 1;
                    left = (512u64 * 1024 * 1024).saturating_sub(
                        file.get_ref()
                            .metadata()
                            .map_or(u64::MAX, |meta| meta.len()),
                    );
                }
                (written, file.finish().is_ok())
            })
            .ok()?;
        pending.0.clear();
        Some(Self {
            timing: std::io::BufWriter::new(timing),
            evidence: std::io::BufWriter::new(evidence),
            evidence_left: 500_000,
            epoch: Instant::now(),
            budget: 500_000,
            sidecars_ok: true,
            tx: Some(tx),
            writer: Some(writer),
            review_scan: false,
            attempted: 0,
            last: None,
            visible: false,
            dropped: 0,
            previous: Vec::new(),
            previous_count: 0,
            gate,
        })
    }
    fn started(&mut self) -> bool {
        if let Some(path) = &self.gate {
            if !path.is_file() {
                return false;
            }
            self.gate = None;
        }
        true
    }

    fn send(&mut self, data: Vec<u8>) -> bool {
        self.attempted += 1;
        if self.tx.as_ref().is_none_or(|tx| tx.try_send(data).is_err()) {
            self.dropped = self.dropped.saturating_add(1);
            let dropped = self.dropped;
            self.scan_log(format_args!("packet_drop queue_dropped={dropped}"));
            false
        } else {
            true
        }
    }
    pub(super) fn hide(&mut self) {
        if self.visible {
            self.sidecars_ok &= self.timing.flush().is_ok();
            self.sidecars_ok &= self.evidence.flush().is_ok();
            let mut frame = crate::ipc::now_ms().to_le_bytes().to_vec();
            frame.extend_from_slice(&[0; 24]);
            frame.extend_from_slice(&self.dropped.to_le_bytes());
            self.visible = !self.send(frame);
            self.last = None;
        }
    }
    pub(super) fn scan_log(&mut self, event: std::fmt::Arguments<'_>) {
        if self.started() && self.evidence_left > 0 {
            self.evidence_left -= 1;
            self.sidecars_ok &= writeln!(self.evidence, "{} {event}", crate::ipc::now_ms()).is_ok();
        }
    }

    // Validate the laser against the submitted BGRA surface and the actual
    // layer that owns each probe. Cached, unchanged panes are not submissions.
    fn laser_submit(
        &mut self,
        surface: &DibSurface,
        bounds: [i32; 4],
        panes: &PanesInner,
        laser: scan::ScanSample,
    ) -> Option<Instant> {
        let row = laser.row;
        let mut hits = 0;
        let mut updates = 0;
        let mut last = None;
        let mut previous = None;
        for x in laser.probes(surface.width) {
            if previous == Some(x) || !laser.core_pixel(surface.pixels(), surface.width, x) {
                continue;
            }
            previous = Some(x);
            for (slot, patch) in panes.presented[..panes.active].iter().enumerate() {
                let [left, top, w, h] = patch.as_ref()?.screen_rect;
                let dx = bounds[0] + x - left;
                let dy = bounds[1] + row - top;
                if (0..w).contains(&dx)
                    && (0..h).contains(&dy)
                    && panes.visible[slot]
                    && unsafe { IsWindowVisible(panes.handles[slot]).as_bool() }
                {
                    hits += 1;
                    if let Some(&(_, at)) = panes.submitted.as_ref()?.iter().find(|p| p.0 == slot) {
                        updates += 1;
                        last = last.max(Some(at));
                    }
                    break;
                }
            }
        }
        let visible = hits >= 3;
        let submit_us = last.map(|t| t.duration_since(self.epoch).as_micros());
        self.scan_log(format_args!(
            "laser row={row} visible_probes={hits} submitted_probes={updates} visible={visible} submit_us={submit_us:?}"
        ));
        last.filter(|_| updates >= 3)
    }

    pub(super) fn record(
        &mut self,
        surface: &DibSurface,
        bounds: [i32; 4],
        count: usize,
        panes: &PanesInner,
        scan: Option<scan::ScanSample>,
        work: Duration,
    ) {
        if !self.started() {
            return;
        }
        let now = Instant::now();
        let wall_ms = crate::ipc::now_ms();
        let confirmed = scan.and_then(|laser| {
            self.laser_submit(surface, bounds, panes, laser)
                .map(|at| (at, laser.progress))
        });
        if panes.active == 0 {
            self.hide();
            return;
        }
        if self.budget > 0 {
            self.budget -= 1;
            self.sidecars_ok &= writeln!(
                self.timing,
                "{},{},{},{},{},{},{}",
                wall_ms,
                confirmed
                    .map_or(now, |(at, _)| at)
                    .duration_since(self.epoch)
                    .as_micros(),
                work.as_micros(),
                confirmed.map_or(-1.0, |(_, progress)| progress),
                count,
                panes.active,
                panes.handles.len()
            )
            .is_ok();
        }
        // Keep every confirmed review submit, including the first frame
        // immediately after a badge update. The start gate still applies.
        let keep_laser = self.review_scan && confirmed.is_some();
        if !patch_due(
            self.last.map(|t| now.duration_since(t)),
            self.review_scan,
            confirmed.is_some(),
        ) {
            return;
        }
        let visible = &panes.presented[..panes.active];
        if !keep_laser && self.visible && self.previous_count == count && self.previous == visible {
            return;
        }
        let mut frame = wall_ms.to_le_bytes().to_vec();
        for v in [
            bounds[0],
            bounds[1],
            surface.width,
            surface.height,
            count as i32,
            panes.active as i32,
        ] {
            frame.extend_from_slice(&v.to_le_bytes());
        }
        frame.extend_from_slice(&self.dropped.to_le_bytes());
        let stride = surface.width as usize;
        let pixels = surface.pixels();
        for patch in &panes.presented[..panes.active] {
            let Some(p) = patch else { return };
            let [x, y, w, h] = p.screen_rect;
            let (x, y) = (x - bounds[0], y - bounds[1]);
            if x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > surface.width || y + h > surface.height
            {
                return;
            }
            for v in [x, y, w, h] {
                frame.extend_from_slice(&v.to_le_bytes());
            }
            for row in y..y + h {
                let start = 4 * (row as usize * stride + x as usize);
                frame.extend_from_slice(&pixels[start..start + 4 * w as usize]);
            }
        }
        if self.send(frame) {
            self.previous.clear();
            self.previous.extend_from_slice(visible);
            self.previous_count = count;
            self.last = Some(now);
            self.visible = true;
        }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        self.tx.take();
        self.sidecars_ok &= self.timing.flush().is_ok();
        self.sidecars_ok &= self.evidence.flush().is_ok();
        if let Some(writer) = self.writer.take() {
            // Count packets abandoned in the bounded queue as well as
            // try_send failures, including losses after the last good frame.
            match writer.join() {
                Ok((written, finished)) => {
                    let _ = writeln!(
                        self.evidence,
                        "{} packets attempted={} written={written} lost={} queue_dropped={} gzip_finished={} sidecars_finished={}",
                        crate::ipc::now_ms(),
                        self.attempted,
                        self.attempted.saturating_sub(written),
                        self.dropped,
                        finished && self.sidecars_ok,
                        self.sidecars_ok,
                    );
                }
                Err(_) => {
                    let _ = writeln!(self.evidence, "packets lost=unknown writer_panicked=true");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn production_never_reads_trace_settings() {
        assert!(Trace::open(None, 42, |_| panic!("unexpected trace lookup")).is_none());
    }

    #[test]
    fn partial_open_preserves_existing_file_and_removes_new_sidecars() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("existing.bgr.gz");
        fs::write(&path, b"existing").unwrap();
        assert!(Trace::open_at(path.clone(), None).is_none());
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn marker_gates_frames_and_probe_events_until_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("start");
        let mut trace = Trace::open(Some(WindowReview { scan: false }), 42, |key| match key {
            "DCC_BUDDY_TRACE_DIR" => Some(dir.path().into()),
            "DCC_BUDDY_TRACE_START" => Some(marker.clone().into()),
            _ => unreachable!(),
        })
        .unwrap();
        assert!(!trace.started());
        trace.scan_log(format_args!("before"));
        fs::write(&marker, []).unwrap();
        assert!(trace.started());
        fs::remove_file(marker).unwrap();
        trace.scan_log(format_args!("after"));
        drop(trace);
        let log = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().unwrap() == "log")
            .unwrap();
        let text = fs::read_to_string(log).unwrap();
        assert!(!text.contains("before"));
        assert!(text.contains("after"));
        assert!(text.contains("attempted=0"));
    }
}
