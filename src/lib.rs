//! Nuclear Strike (1997) recompiled to native code with Cranelift.
//!
//! The player's NUKEPC.EXE is decoded (iced-x86), every function is lifted to Cranelift IR
//! and compiled to host code; game pointers stay 32-bit in a 4 GB guest address space.

/// BEGTEXT, the code segment (its last 0x748 bytes are DirectInput's data formats)
pub const TEXT_START: u32 = 0x410000;
pub const TEXT_END: u32 = 0x4c0f58;

/// The image with BEGTEXT's end from `TEXT_END` on counted as data (DirectInput's data
/// formats `_c_dfDI*`), so discovery takes no pointer into it for code.
pub fn data_after_text(img: &mut image::Image) {
    let Some(k) = img.sections.iter().position(|s| s.exec && s.va <= TEXT_END && TEXT_END < s.va + s.vsize.max(s.rsize)) else {
        return;
    };
    let s = &mut img.sections[k];
    let end = s.va + s.vsize.max(s.rsize);
    let cut = TEXT_END - s.va;
    let tail = image::Section {
        name: s.name.clone(),
        va: TEXT_END,
        vsize: end - TEXT_END,
        raw: s.raw + cut,
        rsize: s.rsize.saturating_sub(cut),
        exec: false,
    };
    s.vsize = cut;
    s.rsize = s.rsize.min(cut);
    img.sections.insert(k + 1, tail);
}

pub mod config;
pub mod cv;
pub mod discover;
pub mod esa;
pub mod image;
pub mod iso;
pub mod jit;
pub mod lift;
pub mod platform;
pub mod rt;
pub mod settings;
pub mod setup;
pub mod smc;
pub mod ver;
pub mod splash;
