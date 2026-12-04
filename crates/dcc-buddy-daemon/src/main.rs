//! Standalone cross-platform visual AI companion daemon (`dcc-buddy-daemon`).
//!
//! Current scaffold provides CLI flag parsing (`--endpoint`, `--version`,
//! `--stdio`) and the deterministic JSONL protocol frame dispatcher skeleton.
//! Platform overlay renderers (Win32 DirectComposition, macOS CoreAnimation,
//! Linux layer-shell) will plug into [`DaemonState`] in Phase 2 of RFC-0001.

use std::io::{self, BufRead, Write};
use std::time::Instant;

use dcc_buddy_protocol::{
    resolve_endpoint, BuddyCommand, BuddyEvent, BuddyPhase, YieldOverlayAck,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Minimal in-memory state machine for the companion daemon.
#[derive(Debug)]
pub struct DaemonState {
    pub phase: BuddyPhase,
    pub yielded_token: Option<u64>,
    pub events_processed: u64,
}

impl Default for DaemonState {
    fn default() -> Self {
        Self {
            phase: BuddyPhase::Standby,
            yielded_token: None,
            events_processed: 0,
        }
    }
}

impl DaemonState {
    /// Handle one JSONL command frame. Returns `Some(response_jsonl)` for
    /// synchronous request/response commands and `None` for fire-and-forget events.
    pub fn handle_jsonl(&mut self, line: &str) -> Result<Option<String>, serde_json::Error> {
        let cmd = BuddyCommand::from_jsonl(line)?;
        match cmd {
            BuddyCommand::Emit { event, .. } => {
                self.events_processed += 1;
                if let BuddyEvent::Phase { phase, .. } = event {
                    self.phase = phase;
                }
                Ok(None)
            }
            BuddyCommand::YieldOverlay { request, .. } => {
                let start = Instant::now();
                self.yielded_token = Some(request.token);
                let ack = YieldOverlayAck {
                    token: request.token,
                    yielded: true,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                };
                let mut json = serde_json::to_string(&ack)?;
                json.push('\n');
                Ok(Some(json))
            }
            BuddyCommand::RestoreOverlay { token, .. } => {
                if self.yielded_token == Some(token) {
                    self.yielded_token = None;
                }
                Ok(None)
            }
            BuddyCommand::Ping { token } => {
                let ack = serde_json::json!({ "pong": token, "version": VERSION });
                Ok(Some(format!("{ack}\n")))
            }
        }
    }
}

struct CliArgs {
    endpoint: String,
    show_version: bool,
    show_help: bool,
    stdio_mode: bool,
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliArgs, String> {
    let mut endpoint = resolve_endpoint();
    let mut show_version = false;
    let mut show_help = false;
    let mut stdio_mode = false;

    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-V" | "--version" => show_version = true,
            "-h" | "--help" => show_help = true,
            "--stdio" => stdio_mode = true,
            "--endpoint" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing value for --endpoint".to_string())?;
                endpoint = value;
            }
            other => {
                if let Some(value) = other.strip_prefix("--endpoint=") {
                    endpoint = value.to_string();
                } else {
                    return Err(format!("unknown argument: {other}"));
                }
            }
        }
    }

    Ok(CliArgs {
        endpoint,
        show_version,
        show_help,
        stdio_mode,
    })
}

fn run_stdio_loop() -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut state = DaemonState::default();

    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match state.handle_jsonl(&line) {
            Ok(Some(resp)) => {
                stdout.write_all(resp.as_bytes())?;
                stdout.flush()?;
            }
            Ok(None) => {}
            Err(err) => {
                eprintln!("dcc-buddy-daemon: invalid frame: {err}");
            }
        }
    }
    Ok(())
}

fn main() {
    let args = match parse_args(std::env::args()) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(2);
        }
    };

    if args.show_version {
        println!("dcc-buddy-daemon {VERSION}");
        return;
    }

    if args.show_help {
        println!(
            "dcc-buddy-daemon {VERSION}\n\nUSAGE:\n    dcc-buddy-daemon [--endpoint <PATH>] [--stdio] [--version]"
        );
        return;
    }

    if args.stdio_mode {
        if let Err(err) = run_stdio_loop() {
            eprintln!("dcc-buddy-daemon: stdio loop error: {err}");
            std::process::exit(1);
        }
        return;
    }

    eprintln!(
        "dcc-buddy-daemon {VERSION} listening on {} (JSONL frame loop ready; pass --stdio for piped mode)",
        args.endpoint
    );
    if let Err(err) = run_stdio_loop() {
        eprintln!("dcc-buddy-daemon: loop error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_buddy_protocol::{BuddyMood, YieldOverlayRequest, PROTOCOL_VERSION};

    #[test]
    fn daemon_state_handles_phase_yield_and_restore() {
        let mut state = DaemonState::default();
        assert_eq!(state.phase, BuddyPhase::Standby);

        let emit_line = BuddyCommand::emit(BuddyEvent::Phase {
            phase: BuddyPhase::Observe,
            mood: Some(BuddyMood::Curious),
            agent_id: Some("cua-1".into()),
            dcc_type: Some("maya".into()),
            hwnd: Some(123),
            tool_name: None,
            summary: Some("Scanning viewport".into()),
        })
        .to_jsonl()
        .unwrap();

        assert_eq!(state.handle_jsonl(&emit_line).unwrap(), None);
        assert_eq!(state.phase, BuddyPhase::Observe);
        assert_eq!(state.events_processed, 1);

        let yield_line = BuddyCommand::YieldOverlay {
            protocol_version: PROTOCOL_VERSION,
            request: YieldOverlayRequest {
                hwnd: Some(123),
                token: 7,
                ttl_ms: 500,
            },
        }
        .to_jsonl()
        .unwrap();

        let resp = state.handle_jsonl(&yield_line).unwrap().expect("ack");
        let ack: YieldOverlayAck = serde_json::from_str(resp.trim()).unwrap();
        assert_eq!(ack.token, 7);
        assert!(ack.yielded);
        assert_eq!(state.yielded_token, Some(7));

        let restore_line = BuddyCommand::RestoreOverlay {
            protocol_version: PROTOCOL_VERSION,
            token: 7,
        }
        .to_jsonl()
        .unwrap();
        assert_eq!(state.handle_jsonl(&restore_line).unwrap(), None);
        assert_eq!(state.yielded_token, None);
    }

    #[test]
    fn cli_args_parse_endpoint_and_version() {
        let parsed = parse_args(vec![
            "dcc-buddy-daemon".into(),
            "--endpoint".into(),
            "/tmp/custom.sock".into(),
            "--version".into(),
        ])
        .unwrap();
        assert_eq!(parsed.endpoint, "/tmp/custom.sock");
        assert!(parsed.show_version);
    }
}
