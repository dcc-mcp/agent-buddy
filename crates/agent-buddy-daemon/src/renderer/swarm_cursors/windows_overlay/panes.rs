//! One render thread and one premultiplied canvas, with compact physical Win32 roots.
use super::*;
use crate::renderer::swarm_cursors::footprint::{self, Patch};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, SetPropW, WINDOW_EX_STYLE};
use windows::core::w;

pub(super) struct Panes {
    handles: Vec<HWND>,
    active: usize,
    style: WINDOW_EX_STYLE,
    affinity: windows::Win32::UI::WindowsAndMessaging::WINDOW_DISPLAY_AFFINITY,
    target: HWND,
}

impl Panes {
    pub(super) fn new(
        first: HWND,
        target: HWND,
        style: WINDOW_EX_STYLE,
        capture_visible: bool,
    ) -> Result<Self, String> {
        let panes = Self {
            handles: vec![first],
            active: 0,
            style,
            target,
            affinity: if capture_visible {
                WDA_NONE
            } else {
                WDA_EXCLUDEFROMCAPTURE
            },
        };
        panes.tag(first)?;
        Ok(panes)
    }

    fn tag(&self, hwnd: HWND) -> Result<(), String> {
        let group = self.handles[0];
        unsafe {
            SetPropW(hwnd, w!("DCC.Buddy.Compositor"), Some(HANDLE(group.0)))
                .map_err(|e| e.to_string())?;
            if !self.target.0.is_null() {
                SetPropW(
                    hwnd,
                    w!("DCC.Buddy.TargetHwnd"),
                    Some(HANDLE(self.target.0)),
                )
                .map_err(|e| e.to_string())?;
            }
            let _ = SetWindowDisplayAffinity(hwnd, self.affinity);
        }
        Ok(())
    }

    pub(super) fn all_hidden(&self) -> bool {
        self.handles
            .iter()
            .all(|h| !unsafe { IsWindowVisible(*h).as_bool() })
    }

    pub(super) fn hide(&mut self) {
        for &h in &self.handles[..self.active] {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        self.active = 0;
    }

    pub(super) fn sync_z_order(&self, maximized: bool) {
        if self.active > 0 {
            sync_overlay_z_order(self.handles[0], self.target, maximized, false);
        }
    }

    pub(super) fn present(
        &mut self,
        surface: &DibSurface,
        bounds: [i32; 4],
        maximized: bool,
    ) -> Result<(), String> {
        let patches = footprint::painted_patches(surface.pixels(), surface.width as usize);
        self.present_patches(surface, bounds, maximized, &patches)
    }

    fn present_patches(
        &mut self,
        surface: &DibSurface,
        bounds: [i32; 4],
        maximized: bool,
        patches: &[Patch],
    ) -> Result<(), String> {
        while self.handles.len() < patches.len() {
            let class = to_wide(OVERLAY_CLASS);
            let title = to_wide(super::super::OVERLAY_WINDOW_TITLE);
            let h = unsafe {
                CreateWindowExW(
                    self.style,
                    PCWSTR(class.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    Some(GetModuleHandleW(None).map_err(|e| e.to_string())?.into()),
                    None,
                )
            }
            .map_err(|e| e.to_string())?;
            if let Err(error) = self.tag(h) {
                unsafe {
                    let _ = DestroyWindow(h);
                }
                return Err(error);
            }
            self.handles.push(h);
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        for (&hwnd, p) in self.handles.iter().zip(patches) {
            // UpdateLayeredWindow changes both the *physical HWND rectangle* and
            // its sampled source. No host-sized transparent presentation is committed.
            unsafe {
                UpdateLayeredWindow(
                    hwnd,
                    None,
                    Some(&POINT {
                        x: bounds[0] + p.left,
                        y: bounds[1] + p.top,
                    }),
                    Some(&SIZE {
                        cx: p.width(),
                        cy: p.height(),
                    }),
                    Some(surface.dc),
                    Some(&POINT {
                        x: p.left,
                        y: p.top,
                    }),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )
            }
            .map_err(|e| e.to_string())?;
        }
        for &h in self.handles.iter().take(self.active).skip(patches.len()) {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        self.active = patches.len();
        if self.active > 0 {
            sync_overlay_z_order(self.handles[0], self.target, maximized, true);
            for pair in self.handles[..self.active].windows(2) {
                let (above, h) = (pair[0], pair[1]);
                unsafe {
                    if !IsWindowVisible(h).as_bool()
                        || GetWindow(h, GW_HWNDPREV).ok() != Some(above)
                    {
                        SetWindowPos(
                            h,
                            Some(above),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE
                                | SWP_NOSIZE
                                | SWP_NOACTIVATE
                                | SWP_NOOWNERZORDER
                                | SWP_SHOWWINDOW,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn group(hwnd: HWND) -> HWND {
    HWND(unsafe { GetPropW(hwnd, w!("DCC.Buddy.Compositor")) }.0)
}

impl Drop for Panes {
    fn drop(&mut self) {
        for &h in self.handles.iter().skip(1) {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}
