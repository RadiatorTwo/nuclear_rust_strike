//! The switches (environment variables `NSTRIKE_<NAME>`) and what CPUID reports. The
//! recompiler core (copied from recomp_kit, which reads command-line options) asks here.

use std::sync::atomic::{AtomicBool, Ordering};

/// A switch's value: the environment variable `NSTRIKE_<name>`.
pub fn env(name: &str) -> Option<String> {
    std::env::var(format!("NSTRIKE_{name}")).ok()
}

/// Is the switch set to something other than "" and "0"?
pub fn env_on(name: &str) -> bool {
    env(name).is_some_and(|v| !v.is_empty() && v != "0")
}

static CPUID_MMX: AtomicBool = AtomicBool::new(true);

/// Whether CPUID reports MMX (edx bit 23). On by default: all of MMX is lifted (`lift/mmx.rs`).
pub fn set_cpuid_mmx(on: bool) {
    CPUID_MMX.store(on, Ordering::Relaxed);
}

/// Does CPUID report MMX? `NSTRIKE_NO_MMX` turns it off for an A/B measurement.
pub fn cpuid_mmx() -> bool {
    CPUID_MMX.load(Ordering::Relaxed) && env("NO_MMX").is_none()
}
