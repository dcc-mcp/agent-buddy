//! Select presentation from the observed gesture, never change the host input.
use super::{
    CoordSpace, InteractionKind, ScreenRect, SessionSnapshot, SwarmCursorEffect, SwarmCursorEvent,
    SwarmCursorTool,
};
use agent_buddy_protocol::skin::{SwarmCursorImpression, SwarmSignalSlot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesture {
    Orbit,
    Pan,
    Zoom,
    Brush,
    Pen,
    Activate,
    Double,
    Context,
    Middle,
    Wheel,
}

fn drag(app: &str, anchor: &str) -> Option<Gesture> {
    use Gesture::*;
    match (app, anchor) {
        ("blender", "drag.middle")
        | ("maya", "drag.alt.left")
        | ("3dsmax", "drag.alt.middle")
        | ("cinema 4d" | "cinema4d", "drag.alt.left") => Some(Orbit),
        ("blender", "drag.shift.middle")
        | ("maya" | "cinema 4d" | "cinema4d", "drag.alt.middle")
        | ("3dsmax" | "nuke", "drag.middle") => Some(Pan),
        ("blender", "drag.ctrl.middle") | ("maya" | "cinema 4d" | "cinema4d", "drag.alt.right") => {
            Some(Zoom)
        }
        ("zbrush" | "substance 3d painter" | "substance painter", "drag.left") => Some(Brush),
        ("photoshop" | "krita", "drag.left") => Some(Pen),
        _ => None,
    }
}

fn classify(session: &SessionSnapshot, label: &str, window: Option<ScreenRect>) -> Option<Gesture> {
    let active = session.active_interaction.as_ref()?;
    let anchor = active.target.anchor.as_deref();
    match &active.kind {
        InteractionKind::Click { .. } if anchor == Some("activate.semantic") => {
            Some(Gesture::Activate)
        }
        InteractionKind::Click { .. } if anchor == Some("click.double") => Some(Gesture::Double),
        InteractionKind::Click { button } if button == "right" => Some(Gesture::Context),
        InteractionKind::Click { button } if button == "middle" => Some(Gesture::Middle),
        InteractionKind::Scrub { .. } if anchor == Some("wheel") => Some(Gesture::Wheel),
        InteractionKind::Drag { from, to } => {
            // Never turn a slider, sidebar, named control or node wire into
            // a guessed viewport operation. A host hint is not proof of an edit.
            if active.target.coord_space != Some(CoordSpace::ScreenPhysical)
                || active.target.element_ref.is_some()
                || active.target.label.is_some()
                || active.target.rect.is_some()
            {
                return None;
            }
            let w = window?;
            if w.width < 500.0 || w.height < 320.0 {
                return None;
            }
            for point in [from, to] {
                let x = (point.x - w.x) / w.width;
                let y = (point.y - w.y) / w.height;
                if !(0.10..=0.80).contains(&x) || !(0.16..=0.88).contains(&y) {
                    return None;
                }
            }
            let app = active
                .target
                .app
                .as_deref()
                .or(session.dcc_type.as_deref())
                .unwrap_or(label);
            let app = app.trim().to_ascii_lowercase();
            drag(app.trim_end_matches(".exe"), anchor?)
        }
        _ => None,
    }
}

pub(super) fn apply(
    event: &mut SwarmCursorEvent,
    session: &SessionSnapshot,
    window: Option<ScreenRect>,
    dpi: f64,
) {
    use Gesture::*;
    use SwarmCursorImpression as Mark;
    use SwarmCursorTool as Tool;
    let Some(gesture) = classify(session, event.name.as_deref().unwrap_or_default(), window) else {
        return;
    };
    let (verb, tool, mark, modifier) = match gesture {
        Orbit => ("Orbit", Tool::Inspect, Mark::Extract, "orbit"),
        Pan => ("Pan", Tool::Inspect, Mark::Grab, "pan"),
        Zoom => ("Dolly", Tool::Inspect, Mark::Extract, "zoom"),
        Brush => ("Brush stroke", Tool::Brush, Mark::Sculpt, "brush"),
        Pen => ("Stroke", Tool::Pen, Mark::Pointer, "pen"),
        Activate => ("Navigating", Tool::Pointer, Mark::Select, "activate"),
        Double => ("Double-click", Tool::Click, Mark::Click, "click.double"),
        Context => ("Right-click", Tool::Click, Mark::Click, "click.right"),
        Middle => ("Middle-click", Tool::Click, Mark::Click, "click.middle"),
        Wheel => ("Scroll", Tool::Inspect, Mark::Scroll, "wheel"),
    };
    event.verb = Some(verb.to_owned());
    event.detail = event.verb.clone();
    event.tool = tool;
    // Physical gestures are shown beside the actor. Keep the working area
    // free of a static line connecting the first and last path samples.
    event.rubber_band_from = None;
    if gesture == Activate {
        // Semantic invocation has no pointer position, physical click or flight.
        event.effect = SwarmCursorEffect::None;
        event.signal = None;
        event.highlight_rect = None;
        event.look_at = None;
        event.look_at_space = None;
        event.space = super::SwarmCursorSpace::WindowNormalized;
        event.x = 0.90;
        event.y = 0.08;
        return;
    }
    event.signal = Some(SwarmSignalSlot {
        impression: mark,
        modifier: Some(modifier.to_owned()),
        ..Default::default()
    });
    if matches!(gesture, Orbit | Pan | Zoom | Brush | Pen) {
        event.effect = SwarmCursorEffect::None;
        // The true aim stays in look_at. Offset across the path normal to
        // avoid covering the destination with the actor and caption.
        if let Some(InteractionKind::Drag { from, to }) =
            session.active_interaction.as_ref().map(|i| &i.kind)
            && let Some(w) = window
        {
            let dx = to.x - from.x;
            let dy = to.y - from.y;
            let reach = 96.0 * dpi.clamp(1.0, 2.5);
            let distance = dx.hypot(dy);
            let factor = reach / distance.max(1.0);
            let margin = reach.min(w.width * 0.18).min(w.height * 0.18);
            let (normal_x, normal_y) = if distance < f64::EPSILON {
                (0.0, -reach)
            } else {
                (-dy * factor, dx * factor)
            };
            event.x = (to.x + normal_x).clamp(w.x + margin, w.x + w.width - margin);
            event.y = (to.y + normal_y).clamp(w.y + margin, w.y + w.height - margin);
        }
    } else if gesture == Wheel {
        event.effect = SwarmCursorEffect::None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::NativeOverlayRenderer;
    use agent_buddy_protocol::{InteractionPhase, InteractionState, ScreenPoint, TargetRef};

    fn fixture(host: &str, anchor: &str) -> SessionSnapshot {
        let mut session: SessionSnapshot = serde_json::from_value(serde_json::json!({
            "session":"agent","role":"model","label":host,"status":"idle",
            "spawned_at_ms":1,"updated_at_ms":10
        }))
        .unwrap();
        session.active_interaction = Some(InteractionState {
            kind: InteractionKind::Drag {
                from: ScreenPoint {
                    x: -750.0,
                    y: 320.0,
                },
                to: ScreenPoint {
                    x: -410.0,
                    y: 240.0,
                },
            },
            phase: InteractionPhase::Begin,
            target: TargetRef {
                anchor: Some(anchor.into()),
                coord_space: Some(CoordSpace::ScreenPhysical),
                ..Default::default()
            },
            started_at_ms: 2,
            updated_at_ms: 10,
        });
        session
    }

    fn event(s: &SessionSnapshot) -> SwarmCursorEvent {
        NativeOverlayRenderer::session_to_cursor_event_with_slot_and_bounds(
            s,
            1,
            Some(ScreenRect {
                x: -1000.0,
                y: 0.0,
                width: 1000.0,
                height: 600.0,
            }),
            1.5,
            11,
        )
    }

    #[test]
    fn host_profiles_preserve_aim_and_leave_pixels_around_the_endpoint_clear() {
        for (app, anchor, verb, tool) in [
            ("Blender", "drag.middle", "Orbit", SwarmCursorTool::Inspect),
            (
                "ZBrush.exe",
                "drag.left",
                "Brush stroke",
                SwarmCursorTool::Brush,
            ),
            ("Maya", "drag.alt.middle", "Pan", SwarmCursorTool::Inspect),
            (
                "3dsmax",
                "drag.alt.middle",
                "Orbit",
                SwarmCursorTool::Inspect,
            ),
            (
                "Cinema 4D",
                "drag.alt.right",
                "Dolly",
                SwarmCursorTool::Inspect,
            ),
            ("Krita", "drag.left", "Stroke", SwarmCursorTool::Pen),
        ] {
            let e = event(&fixture(app, anchor));
            assert_eq!(e.verb.as_deref(), Some(verb), "{app}");
            assert_eq!(e.tool, tool);
            assert!(e.rubber_band_from.is_none());
            assert_eq!(e.look_at, Some([-410.0, 240.0]));
            assert!((e.x + 410.0).hypot(e.y - 240.0) > 60.0);
        }
    }
    #[test]
    fn unknown_modifier_or_slider_does_not_suggest_a_viewport_operation() {
        for (app, anchor) in [
            ("blender", "drag.left"),
            ("other", "drag.middle"),
            ("Maya", "drag.unknown"),
        ] {
            assert_eq!(
                event(&fixture(app, anchor)).verb.as_deref(),
                Some("Dragging")
            );
        }
        let mut s = fixture("ZBrush", "drag.left");
        s.active_interaction.as_mut().unwrap().target.element_ref = Some("slider".into());
        assert_eq!(event(&s).verb.as_deref(), Some("Dragging"));
    }
    #[test]
    fn background_navigation_never_implies_a_mouse_press() {
        let mut s = fixture("DCC Buddy", "activate.semantic");
        s.active_interaction.as_mut().unwrap().kind = InteractionKind::Click {
            button: "left".to_owned(),
        };
        let e = event(&s);
        assert_eq!(e.tool, SwarmCursorTool::Pointer);
        assert!(e.signal.is_none());
        assert!(e.highlight_rect.is_none());
        assert_eq!(e.effect, SwarmCursorEffect::None);
        s.active_interaction.as_mut().unwrap().target.anchor = Some("click.double".into());
        let double = event(&s);
        assert_eq!(double.verb.as_deref(), Some("Double-click"));
        assert_eq!(
            double.signal.unwrap().modifier.as_deref(),
            Some("click.double")
        );
    }
}
