# agent-buddy unified VX + just development & CI entry point
# Usage: vx just <recipe>  (or: vx just --list)

set shell := ["sh", "-cu"]
set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

default:
    @vx just --list

# Verify the pinned VX and just toolchain (org-wide contract).
toolchain-ci:
    vx just --version
    vx lock --check

# Check Rust workspace compiles
check:
    vx cargo check --workspace --all-targets

# Format Rust workspace
fmt:
    vx cargo fmt --all

# Check Rust formatting (CI mode — no writes)
fmt-check:
    vx cargo fmt --all -- --check

# Run Clippy across all workspace crates and targets
clippy:
    vx cargo clippy --workspace --all-targets -- -D warnings

# Run Rust workspace unit & integration tests
test-rust:
    vx cargo test --workspace

# Runtime feedback checks, without launching an external application.
test-feedback:
    vx rustup run 1.95.0 cargo test -p agent-buddy-daemon --lib renderer::

build-feedback:
    vx rustup run 1.95.0 cargo build -p agent-buddy-daemon --bins

# Run zero-dependency Python client unit tests
test-python:
    vx python -m unittest discover -s python/tests -v

# Cross-SDK + skin CLI checks against a freshly built headless daemon (no GUI needed).
test-sdk:
    vx cargo build -p agent-buddy-daemon
    vx python scripts/test_downstream.py --daemon target/debug/agent-buddy-daemon
    vx python scripts/test_skins_cli.py --bin target/debug/agent-buddy-daemon
    npm --prefix js test

# Run headless no-op latency benchmark (< 2 ns target)
bench:
    vx cargo bench -p agent-buddy-client --bench noop_emit

# Smoke-check daemon version & install manifest JSON
smoke:
    vx cargo run -p agent-buddy-daemon -- --version
    vx cargo run -p agent-buddy-daemon --bin agent-buddy -- manifest

# Run full CI verification suite locally
test: fmt-check clippy test-rust test-python smoke

# Build release binaries (pass target triple for cross-builds)
build-release target="":
    {{ if target == "" { "vx cargo build --release -p agent-buddy-daemon --bins" } else { "vx rustup target add " + target } }}
    {{ if target == "" { "" } else { "vx cargo build --release --target " + target + " -p agent-buddy-daemon --bins" } }}

# Package built release binaries and verified install manifest
package-release:
    vx python scripts/package_release.py
