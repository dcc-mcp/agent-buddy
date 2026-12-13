//! Separate the native tool's coordinate space from its companion's exterior.

use agent_buddy_protocol::skin::{SwarmCursorEvent, SwarmCursorSpace};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    pub bounds: [i32; 4],
    pub target: [i32; 4],
    pub dock: Option<[f64; 2]>,
}

impl Placement {
    pub fn inside(target: [i32; 4]) -> Self {
        Self {
            bounds: target,
            target,
            dock: None,
        }
    }

    pub fn floating(target: [i32; 4], work: [i32; 4], dpi: u32) -> Self {
        let [x, y, w, h] = target;
        if w <= 0 || h <= 0 {
            return Self::inside(target);
        }
        let scale = f64::from(dpi.clamp(96, 384)) / 96.0;
        let band = (100.0 * scale).round() as i32;
        let gap = (10.0 * scale).round() as i32;
        let extent = band + gap;
        let right = x.saturating_add(w);
        let bottom = y.saturating_add(h);
        let work_right = work[0].saturating_add(work[2]);
        let work_bottom = work[1].saturating_add(work[3]);
        let top_space = y.saturating_sub(work[1]);
        let bottom_space = work_bottom.saturating_sub(bottom);
        let right_space = work_right.saturating_sub(right);
        let left_space = x.saturating_sub(work[0]);
        // On wide floating windows, offset the horizontal dock off dead-center
        // so it stays clear of centered control banners / top-center Dynamic Islands.
        let horiz_dock_x = if w >= (680.0 * scale).round() as i32 {
            f64::from(w) * 0.74
        } else {
            f64::from(w) * 0.5
        };
        // Avoid squeezing onto the bottom edge right above the taskbar when a tall
        // window sits near the top of the screen and has generous side margin.
        let tight_bottom_for_tall_window =
            h >= work[3] * 65 / 100 && bottom_space < (180.0 * scale).round() as i32;
        let (mut bounds, mut dock) = if top_space >= extent {
            (
                [x, y - extent, w, h.saturating_add(extent)],
                [horiz_dock_x, f64::from(extent) - 14.0 * scale],
            )
        } else if tight_bottom_for_tall_window && right_space >= extent {
            (
                [x, y, w.saturating_add(extent), h],
                [
                    f64::from(w + gap) + f64::from(band) * 0.5,
                    f64::from(h) * 0.28,
                ],
            )
        } else if tight_bottom_for_tall_window && left_space >= extent {
            (
                [x - extent, y, w.saturating_add(extent), h],
                [f64::from(band) * 0.5, f64::from(h) * 0.28],
            )
        } else if bottom_space >= extent {
            (
                [x, y, w, h.saturating_add(extent)],
                [horiz_dock_x, f64::from(h + gap) + f64::from(band) * 0.38],
            )
        } else if right_space >= extent {
            (
                [x, y, w.saturating_add(extent), h],
                [
                    f64::from(w + gap) + f64::from(band) * 0.5,
                    f64::from(h) * 0.32,
                ],
            )
        } else if left_space >= extent {
            (
                [x - extent, y, w.saturating_add(extent), h],
                [f64::from(band) * 0.5, f64::from(h) * 0.32],
            )
        } else {
            return Self::inside(target);
        };
        // Keep room beside controls for the actor's walking/typing/click pose.
        // The observed control itself remains in the original target rectangle.
        if bounds[2] == w {
            if work_right.saturating_sub(right) >= extent {
                bounds[2] = bounds[2].saturating_add(extent);
            } else if x.saturating_sub(work[0]) >= extent {
                bounds[0] = bounds[0].saturating_sub(extent);
                bounds[2] = bounds[2].saturating_add(extent);
                dock[0] += f64::from(extent);
            }
        }
        if bounds[2] > 4096 || bounds[3] > 4096 {
            return Self::inside(target);
        }
        Self {
            bounds,
            target,
            dock: Some(dock),
        }
    }

    pub fn target_local(self) -> [i32; 4] {
        [
            self.target[0] - self.bounds[0],
            self.target[1] - self.bounds[1],
            self.target[2],
            self.target[3],
        ]
    }
}

/// Overlay-local body center for a reserved peer. Slots are spaced along the
/// available rim; a short rim wraps into additional rows clear of the primary.
pub(crate) fn peer_station(
    bounds: [i32; 4],
    target: Option<[i32; 4]>,
    dock: Option<[f64; 2]>,
    slot: usize,
    dpi: u32,
) -> [f64; 2] {
    let [x, y, w, h] = target.unwrap_or(bounds);
    let left = f64::from(x - bounds[0]);
    let top = f64::from(y - bounds[1]);
    let w = f64::from(w.max(1));
    let h = f64::from(h.max(1));
    let scale = f64::from(dpi.clamp(96, 384)) / 96.0;
    let home = dock.unwrap_or([left + w * 0.5, top + (84.0 * scale).min(h * 0.24)]);
    let vertical = home[0] < left || home[0] > left + w;
    let (start, span, depth, origin, inward) = if vertical {
        (top, h, w, home[0], if home[0] < left { 1.0 } else { -1.0 })
    } else {
        (
            left,
            w,
            h,
            home[1],
            if home[1] < top + h * 0.5 { 1.0 } else { -1.0 },
        )
    };
    let pairs = ((span / (320.0 * scale)) as usize).clamp(1, 4);
    let pair = slot / 2 % pairs;
    let row_pitch = 100.0 * scale;
    let rows = (depth * 0.85 / row_pitch).floor() as usize + 1;
    let row = slot / (2 * pairs) % rows;
    let overflow = slot / (2 * pairs * rows);
    // After filling the available rows, bisect existing lateral intervals.
    // Existing stations never move when an additional sibling joins.
    let fraction = if overflow == 0 {
        1.0
    } else {
        let level = 1usize << overflow.ilog2();
        ((overflow - level) as f64 + 0.5) / level as f64
    };
    let margin = (96.0 * scale).min(span * 0.22);
    let anchor = (if vertical { home[1] } else { home[0] } - start).clamp(margin, span - margin);
    let edge = if slot.is_multiple_of(2) {
        margin
    } else {
        span - margin
    };
    let along =
        start + anchor + (edge - anchor) * ((pairs - pair - 1) as f64 + fraction) / pairs as f64;
    let across = origin + inward * row as f64 * row_pitch;
    if vertical {
        [across, along]
    } else {
        [along, across]
    }
}

pub(crate) fn project_event(event: &mut SwarmCursorEvent, target: [i32; 4]) {
    let space = event.space;
    // Project the independent aim first, even when the body needs no conversion: a
    // WindowNormalized aim must still resolve against the target window, not the overlay.
    if let Some(look_at) = event.look_at {
        let las = event.effective_look_at_space();
        let projected = match las {
            SwarmCursorSpace::WindowNormalized => [
                f64::from(target[0]) + look_at[0] * f64::from(target[2]),
                f64::from(target[1]) + look_at[1] * f64::from(target[3]),
            ],
            SwarmCursorSpace::WindowPx => [
                f64::from(target[0]) + look_at[0],
                f64::from(target[1]) + look_at[1],
            ],
            SwarmCursorSpace::ScreenPx => look_at,
        };
        event.look_at = Some(projected);
        event.look_at_space = Some(SwarmCursorSpace::ScreenPx);
    }
    if space == SwarmCursorSpace::ScreenPx {
        return;
    }
    let point = |[x, y]: [f64; 2]| match space {
        SwarmCursorSpace::WindowNormalized => [
            f64::from(target[0]) + x * f64::from(target[2]),
            f64::from(target[1]) + y * f64::from(target[3]),
        ],
        _ => [f64::from(target[0]) + x, f64::from(target[1]) + y],
    };
    let rect = |[x, y, w, h]: [f64; 4]| {
        let [x, y] = point([x, y]);
        let (w, h) = if space == SwarmCursorSpace::WindowNormalized {
            (w * f64::from(target[2]), h * f64::from(target[3]))
        } else {
            (w, h)
        };
        [x, y, w, h]
    };
    // NaN is the planner's hold/follow sentinel; its y value is a slot, not a pixel.
    if !event.x.is_nan() {
        [event.x, event.y] = point([event.x, event.y]);
    }
    event.highlight_rect = event.highlight_rect.map(rect);
    event.zone_rect = event.zone_rect.map(rect);
    event.latch_anchor = event.latch_anchor.map(point);
    event.rubber_band_from = event.rubber_band_from.map(point);
    event.handoff_from = event.handoff_from.map(point);
    event
        .path
        .iter_mut()
        .for_each(|value| *value = point(*value));
    event.space = SwarmCursorSpace::ScreenPx;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_slots_subdivide_after_the_last_row() {
        let p = Placement::floating([900, 640, 520, 280], [0, 0, 2360, 1600], 96);
        let mut centers = std::collections::HashSet::new();
        for slot in 0..32 {
            let [x, y] = peer_station(p.bounds, Some(p.target), p.dock, slot, 96);
            assert!(
                centers.insert((x.to_bits(), y.to_bits())),
                "duplicate station {slot}"
            );
            assert!((0.0..f64::from(p.bounds[2])).contains(&x));
            assert!((0.0..f64::from(p.bounds[3])).contains(&y));
        }
    }

    #[test]
    fn assigned_camera_and_material_stations_are_distinct_without_a_target_rect() {
        let placement = Placement::floating([176, 255, 1536, 1120], [0, 0, 3440, 1440], 144);
        let pos = |slot| {
            peer_station(
                placement.bounds,
                Some(placement.target),
                placement.dock,
                slot,
                144,
            )
        };
        assert!(pos(1)[0] - pos(0)[0] > 1000.0);
        assert_eq!(pos(0)[1], pos(1)[1]);
    }

    #[test]
    fn floating_tool_keeps_the_header_outside_and_the_target_unchanged() {
        let target = [900, 640, 520, 280];
        let placement = Placement::floating(target, [0, 0, 2360, 1600], 192);
        let dock = placement.dock.unwrap();
        assert_eq!(placement.target, target);
        assert!(f64::from(placement.bounds[1]) + dock[1] < f64::from(target[1]));
        assert_eq!(placement.target_local(), [0, 220, 520, 280]);
    }

    #[test]
    fn tool_at_top_uses_exterior_bottom_without_negative_screen_positions() {
        let placement = Placement::floating([-1800, 0, 520, 280], [-1920, 0, 1920, 1080], 96);
        assert_eq!(placement.target_local(), [0, 0, 520, 280]);
        assert!(placement.dock.unwrap()[1] > 280.0);
        assert_eq!(placement.bounds[0], -1800);
    }

    #[test]
    fn no_exterior_space_keeps_a_bounded_inside_fallback() {
        let target = [0, 0, 1920, 1080];
        assert_eq!(
            Placement::floating(target, target, 192),
            Placement::inside(target)
        );
    }

    #[test]
    fn input_coordinates_stay_relative_to_the_native_tool() {
        let mut event: SwarmCursorEvent = serde_json::from_value(serde_json::json!({
            "agent_id":"actor", "x":0.25, "y":0.5, "space":"window_normalized",
            "highlight_rect":[0.1,0.2,0.3,0.4]
        }))
        .unwrap();
        project_event(&mut event, [-1000, 300, 800, 400]);
        assert_eq!([event.x, event.y], [-800.0, 500.0]);
        assert_eq!(event.highlight_rect, Some([-920.0, 380.0, 240.0, 160.0]));
    }

    #[test]
    fn projection_preserves_the_follow_slot_sentinel() {
        let mut event: SwarmCursorEvent = serde_json::from_value(serde_json::json!({
            "agent_id":"actor", "x":0.0, "y":3.0, "space":"window_normalized"
        }))
        .unwrap();
        event.x = f64::NAN;
        project_event(&mut event, [100, 200, 800, 600]);
        assert!(event.x.is_nan());
        assert_eq!(event.y, 3.0);
    }

    #[test]
    fn tall_window_near_top_prefers_open_side_instead_of_bottom_taskbar_strip() {
        // Tall 1360x900 app near the top of a 1920x1040 work area:
        // only 120px left above the taskbar at bottom, but 520px open on the right.
        let target = [40, 20, 1360, 900];
        let work = [0, 0, 1920, 1040];
        let placement = Placement::floating(target, work, 96);
        let dock = placement.dock.expect("exterior dock");
        assert!(
            dock[0] > f64::from(target[2]),
            "tall window near top should dock in open right margin instead of bottom strip, got {dock:?}"
        );
        assert!(dock[1] > 100.0 && dock[1] < 450.0);
    }

    #[test]
    fn wide_floating_window_offsets_top_dock_clear_of_center_banner() {
        let target = [100, 200, 1400, 720];
        let work = [0, 0, 1920, 1040];
        let placement = Placement::floating(target, work, 96);
        let dock = placement.dock.expect("exterior top dock");
        assert!(
            dock[0] > f64::from(target[2]) * 0.65,
            "wide floating top dock should sit off dead-center to clear top banners, got {dock:?}"
        );
    }
}
