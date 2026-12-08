//! Process-local interrupt generation counter replacing `dcc-cua-interrupt`
//! inside the standalone `agent-buddy-daemon` renderer.

use std::sync::atomic::{AtomicU64, Ordering};

static INTERRUPT_GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn interrupt_generation() -> u64 {
    INTERRUPT_GENERATION.load(Ordering::Acquire)
}

pub(crate) fn interrupt_generation_changed(before: u64, now: u64) -> bool {
    before != now
}

#[allow(dead_code)]
pub(crate) fn broadcast_interrupt() {
    INTERRUPT_GENERATION.fetch_add(1, Ordering::AcqRel);
}
