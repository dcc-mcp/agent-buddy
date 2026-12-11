//! Private, never-activated desktop. No input is generated. Exercise the same
//! layered window creation, composition, publication and shutdown as the daemon.
use super::*;
use crate::reducer::BuddyReducer;
use crate::renderer::{NativeOverlayRenderer, SwarmOverlaySettings};
use agent_buddy_protocol::{BuddyEvent, BuddyRole, BuddyStatus, TargetRef};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, EnumDesktopWindows, GetThreadDesktop,
    HDESK, SetThreadDesktop,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, SW_SHOWNOACTIVATE, WindowFromPoint,
};
use windows::core::w;

/// Preserve the PC8 fixture on large displays and fit it onto smaller CI desktops.
fn fixture_bounds() -> (RECT, POINT) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    assert!(width > 0 && height > 0, "private desktop has no display");
    let w = 1518.min(width);
    let h = 1111.min(height);
    let left = 1989.min(width - w);
    let top = 255.min(height - h);
    let bounds = RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    };
    let button = POINT {
        x: left + w / 2,
        y: top + h * 871 / 1111,
    };
    (bounds, button)
}

fn native_worker(desktop: HDESK, target: u64) -> WindowsSwarmOverlay {
    let raw = desktop.0 as usize;
    let queue = Arc::new(SharedQueue {
        ops: Mutex::new(Vec::new()),
        stop: AtomicBool::new(false),
    });
    let thread_queue = queue.clone();
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        unsafe {
            SetThreadDesktop(HDESK(raw as *mut _)).unwrap();
        }
        run_overlay_thread(
            SwarmOverlayConfig {
                target_window_handle: target,
                capture_visible: true,
                export_frame_path: None,
                initial_settings: SwarmOverlaySettings::default(),
            },
            thread_queue,
            tx,
        );
    });
    let hwnd_raw = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    WindowsSwarmOverlay {
        hwnd_raw,
        queue,
        thread: Some(thread),
    }
}

fn sampled_roots(desktop: HDESK, worker: &WindowsSwarmOverlay, extended: bool) -> Vec<[i32; 4]> {
    let mut found = (worker.hwnd_raw, extended, Vec::<[i32; 4]>::new());
    unsafe extern "system" fn inspect(h: HWND, l: LPARAM) -> windows::core::BOOL {
        let (group, extended, rects) = unsafe { &mut *(l.0 as *mut (usize, bool, Vec<[i32; 4]>)) };
        if panes::group(h).0 as usize == *group && unsafe { IsWindowVisible(h).as_bool() } {
            let mut r = RECT::default();
            let read = unsafe {
                if *extended {
                    DwmGetWindowAttribute(
                        h,
                        DWMWA_EXTENDED_FRAME_BOUNDS,
                        (&mut r as *mut RECT).cast(),
                        std::mem::size_of::<RECT>() as u32,
                    )
                } else {
                    GetWindowRect(h, &mut r)
                }
            };
            if read.is_ok() && r.right > r.left && r.bottom > r.top {
                rects.push([r.left, r.top, r.right, r.bottom]);
            }
        }
        true.into()
    }
    unsafe {
        EnumDesktopWindows(
            Some(desktop),
            Some(inspect),
            LPARAM(&mut found as *mut _ as isize),
        )
        .unwrap();
    }
    found.2
}
fn roots(d: HDESK, w: &WindowsSwarmOverlay) -> Vec<[i32; 4]> {
    sampled_roots(d, w, false)
}

fn observe(
    desktop: HDESK,
    w: &WindowsSwarmOverlay,
    f: impl Fn(&[[i32; 4]]) -> bool,
) -> Vec<[i32; 4]> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let r = roots(desktop, w);
        if f(&r) {
            return r;
        }
        assert!(Instant::now() < deadline, "unexpected OS roots: {r:?}");
        std::thread::sleep(Duration::from_millis(15));
    }
}
fn covers(p: POINT, r: &[i32; 4]) -> bool {
    p.x >= r[0] && p.x < r[2] && p.y >= r[1] && p.y < r[3]
}

#[test]
fn native_roots_clear_empty_blender_button_and_cover_real_paint() {
    // A new thread has never created a window or hook on the user's desktop.
    std::thread::spawn(|| unsafe {
        let old=GetThreadDesktop(GetCurrentThreadId()).unwrap();
        let name=to_wide(&format!("BuddyFootprint-{}",std::process::id()));
        let desktop=CreateDesktopW(PCWSTR(name.as_ptr()),None,None,DESKTOP_CONTROL_FLAGS(0),0x10000000,None).unwrap();
        SetThreadDesktop(desktop).unwrap();
        let _=SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (bounds, button) = fixture_bounds();
        let target=CreateWindowExW(WS_EX_TOOLWINDOW,w!("STATIC"),w!("Private Blender bounds fixture"),WS_POPUP,
            bounds.left,bounds.top,bounds.right-bounds.left,bounds.bottom-bounds.top,None,None,None,None).unwrap();
        let _=ShowWindow(target,SW_SHOWNOACTIVATE);
        let host=target.0 as usize as u64;
        let mut stage=native_worker(desktop,0);
        let mut attached=native_worker(desktop,host);
        assert!(roots(desktop,&stage).is_empty());
        assert!(roots(desktop,&attached).is_empty());
        let lead:SwarmCursorEvent=serde_json::from_value(serde_json::json!({
            "agent_id":"director","name":"Director","x":0.50,"y":0.048,"space":"window_normalized","role":"lead"
        })).unwrap();
        stage.push_planned_event(lead);
        let _=observe(desktop,&stage,|r|!r.is_empty() && r.iter().all(|b|!covers(button,b)));
        let mut reducer=BuddyReducer::default();
        for (n,(id,role)) in [("director",BuddyRole::Lead),("camera",BuddyRole::Anim),("material",BuddyRole::Lookdev)].into_iter().enumerate(){
            reducer.reduce(BuddyEvent::SessionStart{session:id.into(),role,label:id.into(),
                 parent:(n!=0).then(||"director".into()),dcc_type:Some("blender".into()),
                 target:Some(TargetRef{pid:Some(std::process::id()),hwnd:Some(host),..Default::default()})},Some(1),n as u64*300);
            reducer.reduce(BuddyEvent::Status{session:id.into(),status:BuddyStatus::Busy,progress:None,detail:None,target:None},Some(1),n as u64*300+1);
        }
        let snap=reducer.snapshot(4000,None);
        let mut plan=NativeOverlayRenderer::plan_owned_overlay(&snap,&reducer.owned_sessions(),|h|h==host,|_|None);
        for ev in plan.remove(&host).unwrap(){attached.push_planned_event(ev);}
        let _=observe(desktop,&attached,|r|r.len()>=2 && r.iter().all(|b|!covers(button,b)));
        // Click-through style alone would pass this hit test on the old full-screen root.
        // Also require every *visible root rectangle* to exclude the photographed point.
        let input_desktop_hit = WindowFromPoint(button);
        // WindowFromPoint can be NULL on a non-input desktop. Query this
        // fixture desktop's actual z-ordered children instead of activating it.
        use windows::Win32::UI::WindowsAndMessaging::{GetDesktopWindow, ChildWindowFromPointEx, CWP_SKIPINVISIBLE, CWP_SKIPTRANSPARENT};
        let desktop_window = GetDesktopWindow();
        let mut desktop_rect = RECT::default();
        GetWindowRect(desktop_window, &mut desktop_rect).unwrap();
        let hit = ChildWindowFromPointEx(desktop_window,POINT{x:button.x-desktop_rect.left,y:button.y-desktop_rect.top},CWP_SKIPINVISIBLE|CWP_SKIPTRANSPARENT);
        assert_eq!(GetAncestor(hit,GA_ROOT),target,"private desktop child hit must resolve to the host");
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(50));
            assert!(roots(desktop,&attached).iter().all(|r|!covers(button,r)));
            assert!(roots(desktop,&stage).iter().all(|r|!covers(button,r)));
        }
        let first=roots(desktop,&stage);
        let second=roots(desktop,&attached);
        let dwm_stage=sampled_roots(desktop,&stage,true);
        let dwm_host=sampled_roots(desktop,&attached,true);
        assert!(first.iter().any(|r|(r[2]-r[0])*(r[3]-r[1])>600));
        assert!(second.len()>1);
        assert!(first.iter().chain(&second).chain(&dwm_stage).chain(&dwm_host).all(|r|!covers(button,r)));
        let at_button=serde_json::from_value(serde_json::json!({
            "agent_id":"control-marker","name":"Review","space":"screen_px","x":button.x,"y":button.y
        })).unwrap();
        attached.push_planned_event(at_button);
        let ink=observe(desktop,&attached,|r|r.iter().any(|b|covers(button,b)));
        println!("Native footprint receipt: {}",serde_json::json!({"point":[button.x,button.y],
           "target_ltrb":[bounds.left,bounds.top,bounds.right,bounds.bottom],"private_child_hit_target":true,"global_window_from_point_returned_target":input_desktop_hit==target,"desktop_roots":first,
           "host_roots":second,"dwm_desktop_roots":dwm_stage,"dwm_host_roots":dwm_host,"genuine_ink_over_point":ink.iter().filter(|r|covers(button,r)).collect::<Vec<_>>() }));
        attached.clear();
        observe(desktop,&attached,|r|r.is_empty());
        attached.stop();stage.stop();
        DestroyWindow(target).unwrap();
        SetThreadDesktop(old).unwrap();
        CloseDesktop(desktop).unwrap();
    }).join().unwrap();
}
