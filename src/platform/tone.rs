//! Terrain tone matching: the terrain is drawn as tiles of 16 x 16 texels (one per grid cell,
//! 512 half units), each a picture of its own from the game's tile set, a little lighter or
//! darker, greener or bluer than its neighbours: a chequerboard. The texture atlas keeps a
//! gutter of one texel beside each tile's rectangle (stride 18) holding the neighbour's edge
//! texels (for filtering). The shader (`glide`'s `seam_offset`, terrain primitives: every
//! corner a projected terrain grid point, `ao::terrain_cell`, flag 8 in the mode) takes half the
//! difference between those and the tile's own edge texels at each edge and spreads it inwards
//! by inverse distance: neighbours meet in the same tone, the middle keeps its own.
//!
//! Tried first: each tile's mean colour against the mean of the tiles at its corners; the
//! tiles' content differs (dark patches), the correction made panels with gradients.
//!
//! Setting `terrain_tone` (F10, Effects page; `NSTRIKE_TERRAIN_TONE=0/1`).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn init() {
    ENABLED.store(crate::settings::get().terrain_tone, Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Relaxed)
}

/// The menu's Effects page: saved, used from the next picture on.
pub fn set_enabled(on: bool) {
    crate::settings::update(|s| s.terrain_tone = on);
    ENABLED.store(on, Relaxed);
}
