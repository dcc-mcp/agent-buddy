//! Offline Windows render path through dirty clearing, rasterization and patch extraction.
use super::super::{behavior::SCAN_DURATION, footprint::PatchScanner, state::SwarmSceneState};
use super::*;
use agent_buddy_protocol::skin::SwarmCursorEvent;
use std::time::{Duration, Instant};

fn scan_scene(bounds: [i32; 4], start: Instant, reduced_motion: bool) -> SwarmSceneState {
    let mut scene = SwarmSceneState {
        target_bounds: Some(bounds),
        reduced_motion,
        ..Default::default()
    };
    let event: SwarmCursorEvent = serde_json::from_str(
        r#"{"agent_id":"scan","x":0.82,"y":0.06,"space":"window_normalized","tool":"inspect","effect":"scan","mood":"work"}"#,
    ).unwrap();
    scene.apply_event(event.normalized().unwrap(), bounds, start);
    scene
}

#[test]
fn scan_first_sample_is_inside_target_and_local_mode_keeps_the_badge() {
    let start = Instant::now();
    let (w, h) = (1920, 1080);
    let mut scene = scan_scene([0, 0, w, h], start, false);
    scene.cursors.get_mut("scan").unwrap().verb = Some("Scanning".into());
    scene.skin.effects.show_label_pill = true;
    scene.step(0.016, start);
    let mut pixels = vec![0; (w * h * 4) as usize];
    let mut dirty = Vec::new();
    let mut scanner = PatchScanner::default();
    for local in [false, true] {
        let mut canvas = Canvas::new(w, h, &mut pixels);
        canvas.clear_rects(&dirty);
        let mut context = GoopSceneContext::maximized_window();
        context.quality.local_activity = local;
        let labels = draw_goop_scene_with_context(
            &mut canvas,
            &[&scene.cursors["scan"]],
            &scene.skin,
            &scene.sprite_cache,
            1.0,
            1.0,
            context,
            &mut |_| 96,
        );
        assert!(
            labels
                .iter()
                .any(|label| label.title_text.contains("Scanning"))
        );
        dirty = canvas.take_dirty();
        let patches = scanner.scan_laser_in_rects(&pixels, w as usize, &dirty);
        assert!(!patches.is_empty());
        if local {
            assert!(patches.len() <= 2, "{patches:?}");
            assert!(patches.iter().all(|p| p.left > w / 2 && p.width() < 240));
            assert!(
                pixels
                    .chunks_exact(w as usize * 4)
                    .all(|row| row[w as usize * 2 + 3] == 0)
            );
        } else {
            assert!(pixels[((24 * w + w / 2) * 4 + 3) as usize] > 160);
        }
    }
}

#[test]
fn scan_planned_under_pressure_keeps_a_thin_moving_target_line_and_label() {
    let start = Instant::now();
    let (w, h) = (1920, 1080);
    let mut scene = scan_scene([0, 0, w, h], start, false);
    let cursor = scene.cursors.get_mut("scan").unwrap();
    cursor.lifecycle_bound = true;
    cursor.verb = Some("Scanning".into());
    scene.skin.effects.show_label_pill = true;
    let mut pixels = vec![0; (w * h * 4) as usize];
    let mut dirty = Vec::new();
    let mut scanner = PatchScanner::default();
    let mut context = GoopSceneContext::maximized_window();
    context.quality.local_activity = true;
    let mut bitmap = None;
    // minuteH: the last two ZBrush submits sampled progress 0.8865 and 0.9883.
    for ms in [300, 450, 600, 750, 798, 890] {
        scene.step(0.033, start + Duration::from_millis(ms));
        let mut canvas = Canvas::new(w, h, &mut pixels);
        canvas.clear_rects(&dirty);
        let labels = draw_goop_scene_with_context(
            &mut canvas,
            &[&scene.cursors["scan"]],
            &scene.skin,
            &scene.sprite_cache,
            1.0,
            1.0,
            context,
            &mut |_| 96,
        );
        assert!(labels.iter().any(|l| l.title_text.contains("Scanning")));
        dirty = canvas.take_dirty();
        let patches = scanner.scan_laser_in_rects(&pixels, w as usize, &dirty);
        let row = ((h - 1) as f32 * ms as f32 / 900.0).round() as i32;
        let strip = patches.iter().find(|p| p.width() > w / 2).unwrap();
        assert!(strip.height() <= 4 && strip.top <= row && strip.bottom > row);
        let bytes = &pixels[(strip.top * w * 4) as usize..(strip.bottom * w * 4) as usize];
        assert_eq!(
            bitmap.get_or_insert_with(|| bytes.to_vec()).as_slice(),
            bytes
        );
        assert!(patches.iter().any(|p| p.height() > 16 && p.width() < w / 2));
        for (y, line) in pixels.chunks_exact(w as usize * 4).enumerate() {
            let alpha = line[w as usize * 2 + 3];
            if y as i32 == row {
                assert!(alpha >= 200, "faint target at {ms} ms: {alpha}");
            } else if (y as i32 - row).abs() > 2 {
                assert_eq!(alpha, 0, "stale strip at {y}");
            }
        }
    }
}

#[test]
fn scan_reduced_motion_never_starts_a_sweep() {
    let start = Instant::now();
    let mut scene = scan_scene([0, 0, 1920, 1080], start, true);
    for ms in [0, 100, 450, 899] {
        scene.step(0.016, start + Duration::from_millis(ms));
        let cursor = &scene.cursors["scan"];
        assert!(cursor.reduced_motion);
        assert!(cursor.scan_progress.is_none());
        assert_ne!(
            cursor.activity,
            agent_buddy_protocol::skin::SwarmCursorEffect::Scan
        );
    }
}

#[test]
fn scan_keeps_host_clear_outside_the_moving_strip() {
    let start = Instant::now();
    let (w, h) = (1920, 1080);
    let mut scene = scan_scene([0, 0, w, h], start, false);
    let mut pixels = vec![0; (w * h * 4) as usize];
    let mut scanner = PatchScanner::default();
    let mut dirty = Vec::new();
    for ms in [150, 300, 450, 600, 750] {
        scene.step(0.016, start + Duration::from_millis(ms));
        let mut canvas = Canvas::new(w, h, &mut pixels);
        canvas.clear_rects(&dirty);
        draw_goop_scene(
            &mut canvas,
            &[&scene.cursors["scan"]],
            &scene.skin,
            &scene.sprite_cache,
            1.0,
            1.0,
            &mut |_| 64,
        );
        dirty = canvas.take_dirty();
        let patches = scanner.scan_laser_in_rects(&pixels, w as usize, &dirty);
        let y = ms as i32 * h / 900;
        assert!(pixels[((y * w + w / 2) * 4 + 3) as usize] > 0);
        assert!(patches.len() <= 7, "at {ms} ms: {patches:?}");
        let mut covered = vec![false; (w * h) as usize];
        for p in patches {
            for row in p.top..p.bottom {
                for x in p.left..p.right {
                    assert!(!std::mem::replace(
                        &mut covered[(row * w + x) as usize],
                        true
                    ));
                }
            }
            if p.left < w * 2 / 3 && p.right > w / 3 && p.bottom > h / 4 {
                assert!(p.top >= y - 20 && p.bottom <= y + 6, "{p:?} at {ms} ms");
            }
        }
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(covered)
                .all(|(px, hit)| px[3] == 0 || hit)
        );
    }
}

#[test]
fn scan_horizontal_spans_match_capsule_coverage() {
    for (left, right) in [(9.25, 117.5), (-20.0, 145.0), (127.25, 204.0)] {
        let mut pixels = vec![0; 128 * 16 * 4];
        let mut canvas = Canvas::new(128, 16, &mut pixels);
        canvas.draw_line(right, 7.25, left, 7.25, 7.0, Rgba::new(22, 185, 230, 236));
        for (i, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let x = (i % 128) as f32 + 0.5;
            let dy = (i / 128) as f32 + 0.5 - 7.25;
            let dx = x - x.clamp(left, right);
            let coverage = (4.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            assert_eq!(px[3], (236.0 * coverage + 0.5) as u8);
        }
    }
}

#[test]
#[ignore = "offline timing benchmark, run with --ignored --nocapture --test-threads=1"]
fn scan_frame_benchmark() {
    for (w, h, scale) in [(1920, 1080, 1.0), (3840, 2160, 1.5)] {
        let mut pixels = vec![0; (w * h * 4) as usize];
        let mut scanner = PatchScanner::default();
        let mut dirty = Vec::new();
        let mut times = Vec::new();
        let mut counts = Vec::new();
        let mut areas = Vec::new();
        // One warmup, then three complete 900 ms sweeps sampled at 60 Hz.
        for pass in 0..4 {
            let start = Instant::now();
            let mut scene = scan_scene([0, 0, w, h], start, false);
            for frame in 0..54 {
                let now = start + SCAN_DURATION * frame / 54;
                let timer = Instant::now();
                scene.step(1.0 / 60.0, now);
                let cursor = &scene.cursors["scan"];
                assert!(cursor.scan_progress.is_some());
                let mut canvas = Canvas::new(w, h, &mut pixels);
                canvas.clear_rects(&dirty);
                draw_goop_scene(
                    &mut canvas,
                    &[cursor],
                    &scene.skin,
                    &scene.sprite_cache,
                    scale,
                    scale,
                    &mut |_| 64,
                );
                dirty = canvas.take_dirty();
                let patches = scanner.scan_laser_in_rects(&pixels, w as usize, &dirty);
                let elapsed = timer.elapsed();
                if pass > 0 {
                    times.push(elapsed);
                    counts.push(patches.len());
                    areas.push(patches.iter().map(|p| p.width() * p.height()).sum::<i32>());
                }
            }
        }
        times.sort_unstable();
        counts.sort_unstable();
        areas.sort_unstable();
        let n = times.len();
        println!(
            "{w}x{h} n={n} p50={:?} p95={:?} patches median={} peak={} peak_pixels={}",
            times[n / 2],
            times[n * 95 / 100],
            counts[n / 2],
            counts[n - 1],
            areas[n - 1]
        );
    }
}
