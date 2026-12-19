//! A compact sweep can move its isolated strip between companion repaints.
//! Keep the DIB authoritative for patch extraction, diagnostics and exports.
use super::super::{goop::scan_row, state::ActiveSwarmCursor};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) struct ScanSample {
    at: Instant,
    pub(super) row: i32,
    pub(super) progress: f32,
    scale: f32,
    target: [f32; 4],
    opacity: f32,
}

impl ScanSample {
    pub(super) fn new(
        cursor: &ActiveSwarmCursor,
        height: i32,
        scale: f32,
        at: Instant,
    ) -> Option<Self> {
        let target = cursor.scan_bounds?;
        let [_, top, _, h] = target;
        if top < 0.0 || h < 1.0 || top >= height as f32 || cursor.merge_age.is_some() {
            return None;
        }
        let h = (top + h).min(height as f32) - top;
        let mut target = target;
        target[3] = h.max(1.0);
        Some(Self {
            at,
            row: scan_row(top, h.max(1.0), cursor.scan_progress?, scale),
            progress: cursor.scan_progress?,
            scale,
            target,
            opacity: cursor.opacity,
        })
    }

    // Probe the actual raster at separated points along the expected core.
    // Transparent pixels, a badge alone, and a stale row are not a sweep.
    pub(super) fn probes(self, width: i32) -> [i32; 5] {
        let [left, _, span, _] = self.target;
        let x0 = left.clamp(0.0, (width - 1) as f32);
        let x1 = (left + span).clamp(x0, (width - 1) as f32);
        [0.1, 0.3, 0.5, 0.7, 0.9].map(|f| (x0 + (x1 - x0) * f).round() as i32)
    }

    pub(super) fn core_pixel(self, pixels: &[u8], width: i32, x: i32) -> bool {
        if self.row < 0 || x < 0 || x >= width {
            return false;
        }
        let i = (self.row as usize * width as usize + x as usize) * 4;
        matches!(pixels.get(i..i + 4), Some(&[b, g, r, a])
            if a >= 32 && b >= g && g > r.saturating_add(a / 6) && b >= a - a / 4)
    }

    // The caller consumes the previous full sample even on success. Never
    // chain translations, or hold a stale pose through an extended stall.
    pub(super) fn translate(
        self,
        next: Self,
        pixels: &mut [u8],
        width: i32,
        dirty: &mut [[i32; 4]],
    ) -> bool {
        if self.target != next.target
            || self.scale != next.scale
            || self.opacity != next.opacity
            || next.at.saturating_duration_since(self.at) > Duration::from_millis(100)
            || next.row <= self.row
            || width <= 256
        {
            return false;
        }
        // Require a separate wide dirty span, including its AA padding.
        // During a crossing the scanner must composite the companion afresh.
        let Some(index) = dirty.iter().position(|&[left, top, right, bottom]| {
            right - left > width / 2
                && top <= self.row - 2
                && bottom >= self.row + 2
                && bottom - top <= 16
        }) else {
            return false;
        };
        let [left, top, right, bottom] = dirty[index];
        let delta = next.row - self.row;
        let stride = width as usize * 4;
        if top + delta < bottom
            || (bottom + delta) as usize > pixels.len() / stride
            || dirty.iter().enumerate().any(|(i, &[_, y0, _, y1])| {
                i != index
                    && ((y0 < bottom && y1 > top) || (y0 < bottom + delta && y1 > top + delta))
            })
        {
            return false;
        }
        // Reject coalesced marks, clipped strips and empty damage. A compact
        // core occupies at most four rows, with two fully covered center rows.
        let center = self.row as usize * stride + ((left + right) / 2) as usize * 4 + 3;
        if pixels[center] == 0
            || pixels[top as usize * stride..(self.row - 2) as usize * stride]
                .iter()
                .chain(&pixels[(self.row + 2) as usize * stride..bottom as usize * stride])
                .any(|&b| b != 0)
        {
            return false;
        }
        let rows = (self.row - 2) as usize * stride..(self.row + 2) as usize * stride;
        pixels.copy_within(rows.clone(), (next.row - 2) as usize * stride);
        pixels[rows].fill(0);
        dirty[index] = [left, top + delta, right, bottom + delta];
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::swarm_cursors::canvas::{Canvas, Rgba};

    #[test]
    fn review_scan_only_moves_the_planned_laser_under_reduced_motion() {
        use super::super::super::{
            goop::{GoopSceneContext, draw_goop_scene_with_context},
            state::SwarmSceneState,
        };
        use agent_buddy_protocol::skin::SwarmCursorEvent;

        let start = Instant::now();
        let bounds = [0, 0, 640, 360];
        let event: SwarmCursorEvent = serde_json::from_str(
            r#"{"agent_id":"review","tool":"inspect","effect":"scan","x":0.82,"y":0.06,"space":"window_normalized"}"#,
        )
        .unwrap();
        for (review_scan, planned) in [(false, true), (true, false), (true, true)] {
            let mut scene = SwarmSceneState {
                reduced_motion: true,
                review_scan,
                target_bounds: Some(bounds),
                ..Default::default()
            };
            if planned {
                scene.apply_planned_event(event.clone(), bounds, start);
            } else {
                scene.apply_event(event.clone(), bounds, start);
            }
            let at = start + Duration::from_millis(450);
            scene.step(0.033, at);
            let cursor = &scene.cursors["review"];
            assert!(cursor.reduced_motion);
            assert_eq!(cursor.scan_progress.is_some(), review_scan && planned);
            if let Some(sample) = ScanSample::new(cursor, 360, 1.0, at) {
                let mut pixels = vec![0; 640 * 360 * 4];
                let mut canvas = Canvas::new(640, 360, &mut pixels);
                draw_goop_scene_with_context(
                    &mut canvas,
                    &[cursor],
                    &scene.skin,
                    &scene.sprite_cache,
                    1.0,
                    1.0,
                    GoopSceneContext::maximized_window(),
                    &mut |_| 64,
                );
                assert_eq!(sample.row, 180);
                assert!(
                    sample
                        .probes(640)
                        .iter()
                        .all(|&x| sample.core_pixel(&pixels, 640, x))
                );
                assert_eq!(
                    scene.motion_demand(at, false, false),
                    super::super::MotionDemand::Burst
                );
                let stale = ScanSample { row: 200, ..sample };
                assert!(!stale.core_pixel(&pixels, 640, 320));
                pixels.fill(255);
                assert!(!sample.core_pixel(&pixels, 640, 320));
                scene.step(0.033, start + Duration::from_millis(901));
                assert!(scene.cursors["review"].scan_progress.is_none());
            } else {
                assert!(!review_scan || !planned);
            }
        }
    }

    #[test]
    fn moving_a_separate_strip_matches_repainting_and_clears_on_handoff() {
        let at = Instant::now();
        let first = ScanSample {
            at,
            row: 48,
            progress: 0.25,
            scale: 1.0,
            target: [0.0, 0.0, 640.0, 180.0],
            opacity: 1.0,
        };
        let next = ScanSample {
            at: at + Duration::from_millis(33),
            row: 80,
            ..first
        };
        for thickness in [2.0, 2.25, 4.0] {
            let paint = |row: i32| {
                let mut pixels = vec![0; 640 * 180 * 4];
                let mut canvas = Canvas::new(640, 180, &mut pixels);
                let cyan = Rgba::new(22, 185, 230, 246);
                canvas.fill_circle(500.0, 130.0, 16.0, cyan);
                canvas.draw_line(0.0, row as f32, 639.0, row as f32, thickness, cyan);
                (canvas.take_dirty(), pixels)
            };
            let (mut dirty, mut pixels) = paint(first.row);
            let before = pixels.clone();
            for invalid in [
                first,
                ScanSample { row: 130, ..next },
                ScanSample { row: 179, ..next },
                ScanSample { scale: 1.5, ..next },
                ScanSample {
                    opacity: 0.5,
                    ..next
                },
                ScanSample {
                    at: at + Duration::from_millis(101),
                    ..next
                },
            ] {
                assert!(!first.translate(invalid, &mut pixels, 640, &mut dirty));
                assert_eq!(pixels, before);
            }
            assert!(first.translate(next, &mut pixels, 640, &mut dirty));
            let (expected_dirty, expected) = paint(next.row);
            assert_eq!(dirty, expected_dirty);
            assert_eq!(pixels, expected);
            Canvas::new(640, 180, &mut pixels).clear_rects(&dirty);
            assert!(pixels.iter().all(|&b| b == 0));
        }
    }
}
