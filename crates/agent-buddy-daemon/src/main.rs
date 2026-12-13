#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        enable_per_monitor_dpi_v2();
        maybe_attach_parent_console();
    }
    std::process::exit(agent_buddy_daemon::run_cli("agent-buddy-daemon", true));
}

#[cfg(windows)]
fn enable_per_monitor_dpi_v2() {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[cfg(windows)]
fn maybe_attach_parent_console() {
    let wants_console = std::env::args().skip(1).any(|arg| {
        matches!(
            arg.as_str(),
            "-h" | "--help"
                | "help"
                | "-V"
                | "--version"
                | "manifest"
                | "status"
                | "update"
                | "ensure"
                | "skin"
        )
    });
    if wants_console {
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        unsafe extern "system" {
            fn AttachConsole(dwProcessId: u32) -> i32;
        }
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
