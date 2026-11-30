//! Depth for the modern effects (ambient occlusion first), as future_rust_cop's `ao.rs`.
//!
//! The game draws like the PlayStation: Glide vertices carry no depth (oow 1, ooz 0.1), the
//! primitives are sorted farthest first. The projections tell it: vec3fp16_ProjectTerrainListASM_
//! (0x4b96c0) and vec3fp16_ProjectModelListASM_ (0x4b98c2) take (eax matrix, edx points
//! {x, y, z} s16, ebx out, ecx view, stack count) and write 8 bytes a point: sx, sy (s16, 1/8
//! pixel), z (u16), on screen (u8 at +6). Both are hooked and every projected point's z is kept
//! by its screen position (`point`); the Glide renderer finds each 3D vertex's z by its
//! position (`depths`). Cleared at every picture shown.

use super::arg;
use crate::rt::{Cpu, EBX, ECX};
use glow::HasContext;
use std::sync::Mutex;
use std::cell::RefCell;
use std::collections::HashMap;

pub const PROJECT_TERRAIN: u32 = 0x4b96c0;
pub const PROJECT_MODEL: u32 = 0x4b98c2;
/// The draw offset x, y (1/8 pixels) the Glide layer adds to a primitive's points (gl_* 0x472f94).
const DRAW_OFFSET: u32 = 0x4ede5c;

/// A fast hash for the points' keys.
#[derive(Default, Clone, Copy)]
pub struct KeyHash(u64);

impl std::hash::Hasher for KeyHash {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u32(b as u32);
        }
    }
    fn write_u32(&mut self, k: u32) {
        self.0 = (self.0.rotate_left(5) ^ k as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

pub type KeyMap<V> = HashMap<u32, V, std::hash::BuildHasherDefault<KeyHash>>;

/// The projected points of a picture: screen position (x | y << 16, 1/8 pixels) -> up to two z
/// (0: none). Open addressing in one array (a hash map's lookup, with its control bytes apart
/// from the entries, took ~7% of the game thread: a lookup for every vertex drawn); an entry
/// is key | z0 << 32 | z1 << 48, empty while z0 is 0 (no point has z 0).
#[derive(Default)]
struct Points {
    slots: Vec<u64>,
    /// the slots in use, in the order made
    used: Vec<u32>,
    /// 32 - log2(slots): the slot is the hash's top bits
    shift: u32,
}

impl Points {
    fn slot(&self, key: u32) -> usize {
        let mask = self.slots.len() - 1;
        // the product's top bits: they depend on all of the key's (bits 8.. depend on x and
        // only y's low 7: points 16 pixels apart in y shared a slot, long probe chains)
        let mut i = (key.wrapping_mul(0x9e37_79b1) >> self.shift) as usize;
        loop {
            let e = self.slots[i];
            if e >> 32 & 0xffff == 0 || e as u32 == key {
                return i;
            }
            i = (i + 1) & mask;
        }
    }

    fn get(&self, key: u32) -> [u16; 2] {
        if self.slots.is_empty() {
            return [0, 0];
        }
        let e = self.slots[self.slot(key)];
        [(e >> 32) as u16, (e >> 48) as u16]
    }

    /// z for the point at `key` (not 0): the first, a second different one, more left out.
    fn add(&mut self, key: u32, z: u16) {
        if 2 * (self.used.len() + 1) > self.slots.len() {
            self.grow();
        }
        let i = self.slot(key);
        let e = self.slots[i];
        let (z0, z1) = ((e >> 32) as u16, (e >> 48) as u16);
        let (z0, z1) = if z0 == 0 {
            self.used.push(i as u32);
            (z, 0)
        } else if z0 == z || z1 != 0 {
            (z0, z1)
        } else {
            (z0, z)
        };
        self.slots[i] = key as u64 | (z0 as u64) << 32 | (z1 as u64) << 48;
    }

    fn grow(&mut self) {
        let old = std::mem::take(&mut self.slots);
        let used = std::mem::take(&mut self.used);
        self.slots = vec![0; (old.len() * 2).max(1 << 14)];
        self.shift = 32 - self.slots.len().trailing_zeros();
        for &i in &used {
            let e = old[i as usize];
            let j = self.slot(e as u32);
            self.slots[j] = e;
            self.used.push(j as u32);
        }
    }

    fn clear(&mut self) {
        for &i in &self.used {
            self.slots[i as usize] = 0;
        }
        self.used.clear();
    }

    /// (key, first z) of every point
    fn iter(&self) -> impl Iterator<Item = (u32, u16)> + '_ {
        self.used.iter().map(|&i| {
            let e = self.slots[i as usize];
            (e as u32, (e >> 32) as u16)
        })
    }
}

/// This picture's projections. The projections and the renderer run on the game's thread.
#[derive(Default)]
struct Frame {
    points: Points,
    found: Vec<[u16; 2]>,
    sure: Vec<u16>,
    /// the points by cells of `CELL` (for `depth_near`), made at its first use in a picture: a
    /// grid of `GRID` x `GRID` cells from (-1, -1); cell k's points are
    /// `cell_points[cell_start[k]..cell_start[k + 1]]`
    cell_start: Vec<u32>,
    cell_points: Vec<(i16, i16, u16)>,
    /// where the next point of a cell goes while sorting (kept: no allocation per picture)
    cell_next: Vec<u32>,
    cells_made: bool,
    /// the terrain's smooth normals (Gouraud) by screen position, view space (y up, as the
    /// shaders' `P`), pointing up out of the ground
    normals: KeyMap<[f32; 3]>,
    /// one terrain list's normals before they go into `normals` (kept: no allocation per picture)
    list_normals: Vec<(u32, [f32; 3])>,
    /// the terrain's grid points (column | row << 16, 512 half units apart) by screen position
    /// (`tone.rs`)
    cells: KeyMap<u32>,
    /// the terrain list's grid: (column, row) -> index (kept: no allocation per picture)
    grid: KeyMap<u32>,
}

/// `depth_near`'s cells: 32 pixels (in 1/8 pixels).
const CELL: i32 = 256;
/// Cells across and down: up to 2000 game pixels (points farther off the screen are left out).
const GRID: i32 = 64;

/// The grid cell of a point (1/8 pixels), if inside.
fn grid_cell(x: i32, y: i32) -> Option<usize> {
    let (i, j) = (x.div_euclid(CELL) + 1, y.div_euclid(CELL) + 1);
    ((0..GRID).contains(&i) && (0..GRID).contains(&j)).then(|| (j * GRID + i) as usize)
}

thread_local! {
    static FRAME: RefCell<Frame> = RefCell::new(Frame::default());
}

/// `NSTRIKE_DEPTH_LOG=1`: every 2 s the projected points, the vertices looked up and found,
/// the draw offset, a vertex and a point (why vertices find no depth).
fn depth_log() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NSTRIKE_DEPTH_LOG").is_some_and(|v| v != "0"))
}

/// The log's counts: projections (terrain, model), points, vertices looked up, found; a vertex
/// (x, y as f32 bits) and a point (key) last seen.
static DLOG: [std::sync::atomic::AtomicU64; 8] = [const { std::sync::atomic::AtomicU64::new(0) }; 8];

fn dlog_add(i: usize, n: u64) {
    DLOG[i].fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

fn dlog_flush() {
    use std::sync::atomic::Ordering::Relaxed;
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    if l.is_some_and(|t| t.elapsed().as_secs() < 2) {
        return;
    }
    *l = Some(std::time::Instant::now());
    let v: Vec<u64> = DLOG.iter().map(|a| a.swap(0, Relaxed)).collect();
    let m = super::mem();
    let (ox, oy) = (m.rd32(DRAW_OFFSET) as i32, m.rd32(DRAW_OFFSET + 4) as i32);
    let (vx, vy) = (f32::from_bits(v[6] as u32), f32::from_bits((v[6] >> 32) as u32));
    let p = v[7] as u32;
    super::log!(
        "depth: scale {}, projections terrain {} model {}, points {}, vertices {} found {}; draw offset ({ox}, {oy}); a vertex ({vx:.2}, {vy:.2}) = 1/8 ({}, {}), a point 1/8 ({}, {})",
        scale(), v[0], v[1], v[2], v[3], v[4], (vx * 8.0 * scale()).round() as i32 - ox, (vy * 8.0 * scale()).round() as i32 - oy, p as u16 as i16, (p >> 16) as u16 as i16
    );
}

fn key(x: i16, y: i16) -> u32 {
    x as u16 as u32 | (y as u16 as u32) << 16
}

fn point(points: &mut Points, x: i16, y: i16, z: u16) {
    if z != 0 {
        points.add(key(x, y), z);
    }
}

/// The camera of the 3D picture (its terrain's projection): pixels (of the game's resolution)
/// per unit at z = 1 in x and y, and the screen's centre in pixels. The projection gives 1/8
/// pixels: sx = x * [0x4d002c] / z * [view] + [view + 8] (at 800x600: 24000, centre 3200; a
/// narrow camera far away).
static CAMERA: Mutex<[f32; 4]> = Mutex::new([0.0; 4]);
/// The same picture's view of the world (`View`).
static VIEW: Mutex<Option<View>> = Mutex::new(None);

/// How the 3D picture sees the world, from its terrain's projection: a world point p (y up)
/// is cx = rot[0..3] . (p - cam), cy = rot[3..6] . (p - cam), cz = rot[6..9] . (p - cam)
/// (cz the depth the projected points have), on the screen at (cx, cy) / cz * focal + centre
/// plus the Glide layer's draw offset, in game pixels.
#[derive(Clone, Copy)]
pub struct View {
    pub rot: [f32; 9],
    pub cam: [i32; 3],
    pub focal: (f32, f32),
    pub centre: (f32, f32),
}

pub fn view() -> Option<View> {
    *VIEW.lock().unwrap()
}

/// Projected points per game pixel (f32 bits): the projection may work at a multiple of the
/// game's resolution, the renderer dividing (seen 2026-11-29: at 640x480 its centre was
/// (640, 480), the vertices in 1/16 pixels; before, no vertex found its depth and every effect
/// needing it was gone). From the terrain projection's centre against the resolution.
static SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

fn scale() -> f32 {
    f32::from_bits(SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The sun of the same picture (`shadows::sun`).
static SUN: Mutex<Option<[f32; 3]>> = Mutex::new(None);

/// Toward the sun in view space, as read with the camera.
pub fn sun() -> Option<[f32; 3]> {
    *SUN.lock().unwrap()
}

/// The projection's centre in game pixels.
pub fn centre() -> Option<(f32, f32)> {
    let cam = *CAMERA.lock().unwrap();
    (cam[0] > 0.0).then_some((cam[2], cam[3]))
}

/// Game pixels to target pixels for the 3D picture (`glide`'s view): x = ox + x * kx, y from
/// the top = oy + y * ky.
pub type Map = [f32; 4];

/// The camera in target pixels (`target` its size, `map` the 3D picture's): focal (x, y) and
/// centre (GL's, from below). None before a terrain was projected.
pub fn camera(target: (u32, u32), map: Map) -> Option<((f32, f32), (f32, f32))> {
    let cam = *CAMERA.lock().unwrap();
    if cam[0] <= 0.0 || cam[1] <= 0.0 {
        return None;
    }
    let [ox, oy, kx, ky] = map;
    Some(((cam[0] * kx, cam[1] * ky), (ox + cam[2] * kx, target.1 as f32 - (oy + cam[3] * ky))))
}

fn project(c: &mut Cpu, addr: u32) {
    let (out, n) = (c.r[EBX], arg(c, 0));
    let m = super::mem();
    if addr == PROJECT_TERRAIN {
        let f = |a: u32| f32::from_bits(m.rd32(a));
        let (k, v) = (f(0x4d002c), c.r[ECX]);
        // the centre in the middle of a screen twice the resolution: scale 2 (a cockpit's
        // smaller window rounds to 1)
        let res = super::glide::resolution();
        let s = (2.0 * f(v + 0xc) / 8.0 / res.1.max(1) as f32).round().clamp(1.0, 4.0);
        SCALE.store(s.to_bits(), std::sync::atomic::Ordering::Relaxed);
        let d = 8.0 * s;
        *CAMERA.lock().unwrap() = [k * f(v) / d, k * f(v + 4) / d, f(v + 8) / d, f(v + 0xc) / d];
        *SUN.lock().unwrap() = super::shadows::sun();
        // the camera's matrix (3 x 3 i16, 4096 = 1; the projection's floats are it / 8192 for
        // terrain points in half units: their depth would be half) and place
        let e = |i: u32| m.rd16(0x503f6a + 2 * i) as i16 as f32 / 4096.0;
        let (ox, oy) = (m.rd32(DRAW_OFFSET) as i32 as f32 / 8.0, m.rd32(DRAW_OFFSET + 4) as i32 as f32 / 8.0);
        *VIEW.lock().unwrap() = Some(View {
            rot: std::array::from_fn(|i| e(i as u32)),
            cam: [0, 4, 8].map(|o| m.rd32(0x503f54 + o) as i32),
            focal: (k * f(v) / d, k * f(v + 4) / d),
            centre: (f(v + 8) / d + ox, f(v + 0xc) / d + oy),
        });
    }
    let (src, mat) = (c.r[crate::rt::EDX], c.r[crate::rt::EAX]);
    super::projection::run(c, addr, addr == PROJECT_MODEL);
    if addr == PROJECT_TERRAIN && (super::sunlight::enabled() || super::tone::enabled()) {
        terrain_normals(src, mat, out, n);
    }
    if depth_log() {
        dlog_add(if addr == PROJECT_TERRAIN { 0 } else { 1 }, 1);
        dlog_add(2, n.min(0x10000) as u64);
        if n > 0 {
            DLOG[7].store(key(m.rd16(out) as i16, m.rd16(out + 2) as i16) as u64, std::sync::atomic::Ordering::Relaxed);
        }
        dlog_flush();
    }
    // one borrow for the whole list (one per point cost ~2% of the game thread)
    FRAME.with_borrow_mut(|f| {
        for k in 0..n.min(0x10000) {
            let r = out + 8 * k;
            point(&mut f.points, m.rd16(r) as i16, m.rd16(r + 2) as i16, m.rd16(r + 4));
        }
    });
}

pub fn project_terrain(c: &mut Cpu) {
    project(c, PROJECT_TERRAIN);
}

pub fn project_model(c: &mut Cpu) {
    project(c, PROJECT_MODEL);
}

/// At every picture shown: the next one projects anew.
pub fn clear() {
    FRAME.with_borrow_mut(|f| {
        f.points.clear();
        f.cells_made = false;
        f.normals.clear();
        f.cells.clear();
    });
}

/// The terrain's smooth normals (Gouraud). The game projects the whole visible terrain as one
/// list: a grid of points 512 apart in x and z (half units, rows of varying length: the view's
/// trapezoid; water points sway a little), y the height. A point's normal comes from its
/// neighbours' heights (central differences, one-sided at the edge), turned into view space by
/// the projection's matrix (eax: 3 x 3 floats, cx = x m0 + y m3 + z m6, ...), and kept by the
/// point's screen position for the renderer (`normal_at`).
fn terrain_normals(src: u32, mat: u32, out: u32, n: u32) {
    let m = super::mem();
    let mf = |i: u32| f32::from_bits(m.rd32(mat + 4 * i));
    let mm: [f32; 12] = std::array::from_fn(|i| mf(i as u32));
    let n = n.min(0x10000);
    let pt = |k: u32| [0, 2, 4].map(|o| m.rd16(src + 6 * k + o) as i16 as f32);
    let cell = |p: [f32; 3]| ((p[0] / 512.0).round() as i32, (p[2] / 512.0).round() as i32);
    let gk = |(i, j): (i32, i32)| i as u16 as u32 | (j as u16 as u32) << 16;
    FRAME.with_borrow_mut(|f| {
        let Frame { normals, cells, grid, list_normals, .. } = f;
        grid.clear();
        list_normals.clear();
        let mut away = 0usize;
        for k in 0..n {
            grid.insert(gk(cell(pt(k))), k);
        }
        for k in 0..n {
            let p = pt(k);
            let (i, j) = cell(p);
            let r = out + 8 * k;
            let at_screen = key(m.rd16(r) as i16, m.rd16(r + 2) as i16);
            cells.insert(at_screen, gk((i, j)));
            let at = |di: i32, dj: i32| grid.get(&gk((i + di, j + dj))).map(|&q| pt(q));
            // the slope along x and z: (dy, dx) over the neighbours there
            let slope = |a: Option<[f32; 3]>, b: Option<[f32; 3]>, axis: usize| -> f32 {
                let (a, b) = (a.unwrap_or(p), b.unwrap_or(p));
                let d = b[axis] - a[axis];
                if d.abs() < 1.0 { 0.0 } else { (b[1] - a[1]) / d }
            };
            let sx = slope(at(-1, 0), at(1, 0), 0);
            let sz = slope(at(0, -1), at(0, 1), 2);
            let nw = [-sx, 1.0, -sz];
            // into the camera's space (y down), then the shaders' (y up)
            let cam = |v: [f32; 3]| [v[0] * mm[0] + v[1] * mm[3] + v[2] * mm[6], v[0] * mm[1] + v[1] * mm[4] + v[2] * mm[7], v[0] * mm[2] + v[1] * mm[5] + v[2] * mm[8]];
            let c = cam(nw);
            let pc = cam(p);
            let pc = [pc[0] + mm[9], pc[1] + mm[10], pc[2] + mm[11]];
            let mut v = [c[0], -c[1], c[2]];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if !(l > 0.0) {
                continue;
            }
            v = v.map(|e| e / l);
            // turned away from the camera (the position in the shaders' space: y flipped too)
            if v[0] * pc[0] - v[1] * pc[1] + v[2] * pc[2] > 0.0 {
                away += 1;
            }
            list_normals.push((at_screen, v));
        }
        // The side is the list's, not each point's: the visible ground mostly faces the camera.
        // A point's own smooth normal may face away where the ground is steep (a ridge's top,
        // a narrow gap's far wall): turned round by itself it pointed into the ground, lit from
        // below: dark triangles (2026-11-30).
        let flip = 2 * away > list_normals.len();
        for &(k, v) in list_normals.iter() {
            normals.insert(k, if flip { v.map(|e| -e) } else { v });
        }
    });
}

/// The terrain's smooth normal at a vertex (x, y in pixels of the game's resolution), as
/// `depths` finds the depth.
pub fn normal_at(x: f32, y: f32) -> Option<[f32; 3]> {
    let k = screen_key(x, y);
    FRAME.with_borrow(|f| f.normals.get(&k).copied())
}

/// The terrain's grid point (column, row) projected at a vertex (x, y in pixels of the game's
/// resolution), as `normal_at`.
pub fn terrain_cell(x: f32, y: f32) -> Option<(i32, i32)> {
    let k = screen_key(x, y);
    FRAME.with_borrow(|f| f.cells.get(&k).map(|&c| (c as u16 as i16 as i32, (c >> 16) as u16 as i16 as i32)))
}

/// A vertex's key among the projected points (its place in 1/8 pixels, the draw offset off).
fn screen_key(x: f32, y: f32) -> u32 {
    let m = super::mem();
    let (ox, oy) = (m.rd32(DRAW_OFFSET) as i32, m.rd32(DRAW_OFFSET + 4) as i32);
    let s = 8.0 * scale();
    let r = |v: f32| (v + 0.5f32.copysign(v)) as i32;
    let (x, y) = (r(x * s) - ox, r(y * s) - oy);
    key(x as i16, y as i16)
}

/// The z of the projected point nearest to (x, y) (pixels of the game's resolution) within
/// `reach` pixels (at most 32): for a glow, a sprite the game placed without projecting a
/// point there.
pub fn depth_near(x: f32, y: f32, reach: f32) -> Option<f32> {
    let m = super::mem();
    let (ox, oy) = (m.rd32(DRAW_OFFSET) as i32, m.rd32(DRAW_OFFSET + 4) as i32);
    let s = 8.0 * scale();
    let (x, y) = (x * s - ox as f32, y * s - oy as f32);
    let reach = (reach * s).min(CELL as f32);
    FRAME.with_borrow_mut(|f| {
        if !f.cells_made {
            // the points sorted by cell (counting sort)
            let Frame { points, cell_start, cell_points, .. } = f;
            let cells = (GRID * GRID) as usize;
            cell_start.clear();
            cell_start.resize(cells + 1, 0);
            let at = |k: u32| grid_cell(k as u16 as i16 as i32, (k >> 16) as u16 as i16 as i32);
            for (k, _) in points.iter() {
                if let Some(c) = at(k) {
                    cell_start[c + 1] += 1;
                }
            }
            for c in 0..cells {
                cell_start[c + 1] += cell_start[c];
            }
            cell_points.clear();
            cell_points.resize(cell_start[cells] as usize, (0, 0, 0));
            let next = &mut f.cell_next;
            next.clear();
            next.extend_from_slice(cell_start);
            for (k, z) in points.iter() {
                if let Some(c) = at(k) {
                    cell_points[next[c] as usize] = (k as u16 as i16, (k >> 16) as u16 as i16, z);
                    next[c] += 1;
                }
            }
            f.cells_made = true;
        }
        // by squared distance (hypot took most of the search's time); only the cells the
        // square of `reach` around (x, y) touches (at most 2 x 2: reach is at most a cell)
        let mut best: Option<(f32, u16)> = None;
        let reach2 = reach * reach;
        let span = |a: f32| ((a - reach).floor() as i32).div_euclid(CELL)..=((a + reach).floor() as i32).div_euclid(CELL);
        for cj in span(y) {
            for ci in span(x) {
                let Some(c) = grid_cell(ci * CELL, cj * CELL) else { continue };
                for &(px, py, z) in &f.cell_points[f.cell_start[c] as usize..f.cell_start[c + 1] as usize] {
                    let (dx, dy) = (px as f32 - x, py as f32 - y);
                    let d = dx * dx + dy * dy;
                    if d <= reach2 && best.is_none_or(|b| d < b.0) {
                        best = Some((d, z));
                    }
                }
            }
        }
        best.map(|(_, z)| z as f32)
    })
}

/// The z of a primitive's vertices (x, y in pixels of the game's resolution) into `out`, 0
/// where none is known. True when every vertex is a projected point.
pub fn depths(verts: impl ExactSizeIterator<Item = (f32, f32)>, out: &mut Vec<f32>) -> bool {
    out.clear();
    let n = verts.len();
    FRAME.with_borrow_mut(|f| {
        let Frame { points, found, sure, .. } = f;
        found.clear();
        // the renderer adds the draw offset (the 3D window's corner: (10, 10) pixels at 800x600
        // in the cockpit HUD modes) to the projected points
        let m = super::mem();
        let (ox, oy) = (m.rd32(DRAW_OFFSET) as i32, m.rd32(DRAW_OFFSET + 4) as i32);
        let log = depth_log();
        let s = 8.0 * scale();
        found.extend(verts.map(|(x, y)| {
            if log {
                DLOG[6].store(x.to_bits() as u64 | (y.to_bits() as u64) << 32, std::sync::atomic::Ordering::Relaxed);
            }
            // rounded half away from zero as round() does, inline (round() was a call)
            let r = |v: f32| (v + 0.5f32.copysign(v)) as i32;
            let (x, y) = (r(x * s) - ox, r(y * s) - oy);
            points.get(key(x as i16, y as i16))
        }));
        if log {
            dlog_add(3, n as u64);
            dlog_add(4, found.iter().filter(|f| f[0] != 0).count() as u64);
        }
        // the common case: one z at every vertex
        if found.iter().all(|f| f[0] != 0 && f[1] == 0) {
            out.extend(found.iter().map(|f| f[0] as f32));
            return true;
        }
        // a reference: the vertices with one candidate (their median), else any candidate
        sure.clear();
        sure.extend(found.iter().filter(|f| f[0] != 0 && f[1] == 0).map(|f| f[0]));
        sure.sort_unstable();
        let reference = sure.get(sure.len() / 2).copied().or_else(|| found.iter().find(|f| f[0] != 0).map(|f| f[0]));
        let Some(r) = reference else {
            out.resize(n, 0.0);
            return false;
        };
        out.extend(found.iter().map(|f| match *f {
            [0, _] => r,
            [a, 0] => a,
            [a, b] => if a.abs_diff(r) <= b.abs_diff(r) { a } else { b },
        } as f32));
        found.iter().all(|f| f[0] != 0)
    })
}

static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// At start: the setting.
pub fn init() {
    ENABLED.store(crate::settings::get().ambient_occlusion, std::sync::atomic::Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The F10 menu: saved, used from the next picture on.
pub fn set_enabled(on: bool) {
    crate::settings::update(|s| s.ambient_occlusion = on);
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The depth is made: for the AO, the dynamic lights, the shadows, the heat shimmer, the bloom (its mask), the depth buffer or the sunlight.
pub fn depth_wanted() -> bool {
    enabled() || super::lights::enabled() || super::shadows::enabled() || super::bloom::enabled() || super::heat::enabled() || super::particles::enabled() || super::zbuffer::enabled() || super::sunlight::enabled()
}

/// `NSTRIKE_GBUFFER`: 0 the picture, 1 the depth, 2 the AO alone, 3 the lights alone, 4 the
/// shadows alone, 5 the bloom alone, 6 the sunlight's terrain, water and factor, 7 the solid
/// 3D surfaces' own colour (texture without the vertex colour), 8 the vertex colour alone.
pub fn debug_view() -> i32 {
    static V: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *V.get_or_init(|| match std::env::var("NSTRIKE_GBUFFER").as_deref() {
        Ok("depth") => 1,
        Ok("ao") => 2,
        Ok("lights") => 3,
        Ok("shadows") => 4,
        Ok("bloom") => 5,
        Ok("sun") => 6,
        Ok("albedo") => 7,
        Ok("vcol") => 8,
        _ => 0,
    })
}

/// A number from the environment, for tuning (read once: some are asked per primitive).
pub fn tune(name: &'static str, default: f32) -> f32 {
    static READ: Mutex<Vec<(&str, Option<f32>)>> = Mutex::new(Vec::new());
    let mut r = READ.lock().unwrap();
    let v = match r.iter().find(|e| e.0 == name) {
        Some(e) => e.1,
        None => {
            let v = std::env::var(name).ok().and_then(|v| v.parse().ok());
            r.push((name, v));
            v
        }
    };
    v.unwrap_or(default)
}

/// The occlusion's reach in object units (a tree is ~700 high), and how strongly it darkens.
const RADIUS: f32 = 500.0;
const STRENGTH: f32 = 1.0;

pub const VS: &str = r#"
void main() {
    gl_Position = vec4(float((gl_VertexID & 1) * 4 - 1), float((gl_VertexID >> 1) * 4 - 1), 0.0, 1.0);
}
"#;

/// Shared by the passes: the depth attachment (multisampled: sample 0) and view positions.
pub const COMMON: &str = r#"
#ifdef MS
uniform sampler2DMS gdepth;
#else
uniform sampler2D gdepth;
#endif
uniform ivec2 size;     // the target in pixels
uniform vec2 focal;     // pixels per unit at z = 1, x and y
uniform vec2 centre;    // the projection's centre in pixels (GL's, from below)
vec2 G(ivec2 q) {
    return texelFetch(gdepth, clamp(q, ivec2(0), size - 1), 0).rg;
}
vec3 P(vec2 q, float z) {
    return vec3((q - centre) * z / focal, z);
}
// the normal at q (depth z, place p) from the neighbours s pixels away on the side nearer in
// depth (not across an edge), facing the camera
vec3 N(ivec2 q, float z, vec3 p, int s) {
    float zr = G(q + ivec2(s, 0)).r, zl = G(q - ivec2(s, 0)).r;
    float zu = G(q + ivec2(0, s)).r, zd = G(q - ivec2(0, s)).r;
    vec3 dx = (zl <= 0.0 || zr > 0.0 && abs(zr - z) < abs(z - zl)) ? P(vec2(q + ivec2(s, 0)), zr > 0.0 ? zr : z) - p : p - P(vec2(q - ivec2(s, 0)), zl);
    vec3 dy = (zd <= 0.0 || zu > 0.0 && abs(zu - z) < abs(z - zd)) ? P(vec2(q + ivec2(0, s)), zu > 0.0 ? zu : z) - p : p - P(vec2(q - ivec2(0, s)), zd);
    vec3 n = cross(dx, dy);
    n = length(n) > 0.0 ? normalize(n) : vec3(0.0, 0.0, -1.0);
    return dot(n, p) > 0.0 ? -n : n;
}
"#;

const AO_FS: &str = r#"
uniform float radius;
uniform float max_px;
uniform int use_ao;      // the occlusion (else 1)
uniform int use_sun;     // the sun's shadow (shadows.rs)
uniform float sun_k;
out vec4 o;
const int SAMPLES = 12;
float occlusion(ivec2 q, float z, vec3 p, vec3 n, float ign) {
    float rpx = min(radius * focal.y / z, max_px);
    if (rpx < 2.0) return 1.0;
    float a = 6.2831853 * ign;
    float occ = 0.0;
    for (int i = 0; i < SAMPLES; i++) {
        float t = (float(i) + 0.5) / float(SAMPLES);
        float ang = a + float(i) * 2.3999632;
        vec2 s = vec2(q) + vec2(cos(ang), sin(ang)) * t * rpx;
        float zs = G(ivec2(s)).r;
        if (zs <= 0.0) continue;
        vec3 v = P(s, zs) - p;
        float d = length(v);
        if (d < 1e-3) continue;
        occ += max(dot(v / d, n) - 0.05, 0.0) * (1.0 - smoothstep(0.5 * radius, radius, d));
    }
    return pow(clamp(1.0 - 4.0 * occ / float(SAMPLES), 0.0, 1.0), 2.0);
}
void main() {
    ivec2 q = ivec2(gl_FragCoord.xy) * 2;
    float z = G(q).r;
    if (z <= 0.0) { o = vec4(1.0); return; }
    vec3 p = P(vec2(q), z);
    vec3 n = N(q, z, p, 2);
    // a different turn of the samples at every pixel (interleaved gradient noise), blurred after
    float ign = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    float v = use_ao != 0 ? occlusion(q, z, p, n, ign) : 1.0;
    if (use_sun != 0) v *= 1.0 - sun_k * shadow(p, n);
    o = vec4(v);
}
"#;

/// The blur and the upsampling weigh neighbours by how near their depth is: within `edge`
/// units (the camera is far and narrow: the depth's spread in a picture is small).
const BLUR_FS: &str = r#"
uniform sampler2D ao;
uniform ivec2 dir;
uniform float edge;
out vec4 o;
void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    ivec2 hs = textureSize(ao, 0);
    float z = G(p * 2).r;
    float sum = 0.0, wsum = 0.0;
    for (int k = -4; k <= 4; k++) {
        ivec2 s = clamp(p + dir * k, ivec2(0), hs - 1);
        float zs = G(s * 2).r;
        float w = exp(-float(k * k) / 10.0);
        if (z > 0.0) w *= max(1.0 - abs(zs - z) / edge, 0.0);
        sum += texelFetch(ao, s, 0).r * w;
        wsum += w;
    }
    o = vec4(wsum > 0.0 ? sum / wsum : 1.0);
}
"#;

const APPLY_FS: &str = r#"
uniform sampler2D ao;
uniform float strength;
uniform float edge;
uniform int show;       // 0 the AO as a factor, 1 the depth, 2 the AO alone
uniform int use_sun;    // the sun's shadow here, at full resolution (high quality)
uniform float sun_k;
out vec4 o;
void main() {
    ivec2 q = ivec2(gl_FragCoord.xy);
    vec2 g = G(q);
    float z = g.r;
    if (show == 1) { o = vec4(vec3(z > 0.0 ? clamp(1.0 - (z - 9000.0) / 9000.0, 0.05, 1.0) : 0.0), 1.0); return; }
    float v = 1.0;
    if (z > 0.0) {
        // the four nearest half-resolution values, weighed by how near their depth is
        ivec2 hs = textureSize(ao, 0);
        vec2 h = (vec2(q) + 0.5) * 0.5 - 0.5;
        ivec2 b = ivec2(floor(h));
        vec2 f = h - floor(h);
        float sum = 0.0, wsum = 0.0;
        for (int k = 0; k < 4; k++) {
            ivec2 o2 = ivec2(k & 1, k >> 1);
            ivec2 c = clamp(b + o2, ivec2(0), hs - 1);
            float zc = G(c * 2).r;
            float w = (o2.x == 1 ? f.x : 1.0 - f.x) * (o2.y == 1 ? f.y : 1.0 - f.y);
            w *= max(1.0 - abs(zc - z) / edge, 0.001);
            sum += texelFetch(ao, c, 0).r * w;
            wsum += w;
        }
        v = sum / wsum;
        if (use_sun != 0) {
            vec3 p = P(vec2(q), z);
            v *= 1.0 - sun_k * shadow(p, N(q, z, p, 1));
        }
    }
    if (show == 2) { o = vec4(vec3(v), 1.0); return; }
    o = vec4(vec3(mix(1.0, v, strength * (1.0 - clamp(g.g, 0.0, 1.0)))), 1.0);
}
"#;

/// A half-resolution texture and its framebuffer.
type Half = (glow::Texture, glow::Framebuffer);

/// The passes' programs (single-sampled and multisampled depth), their half-resolution
/// textures and framebuffers. Made and used on the game's thread (framebuffers are not shared).
pub struct Ssao {
    progs: [[glow::Program; 2]; 3],
    vao: glow::VertexArray,
    half: Option<((i32, i32), [Half; 2])>,
}

impl Ssao {
    pub fn new(gl: &glow::Context) -> Ssao {
        let prog = |fs: &str, ms: bool| super::gl::compile(gl, VS, &format!("{}{COMMON}{}{fs}", if ms { "#define MS\n" } else { "" }, super::shadows::GLSL));
        let progs = [AO_FS, BLUR_FS, APPLY_FS].map(|fs| [prog(fs, false), prog(fs, true)]);
        let vao = unsafe { gl.create_vertex_array().expect("GL vertex array") };
        Ssao { progs, vao, half: None }
    }

    pub fn delete(&mut self, gl: &glow::Context) {
        unsafe {
            for p in self.progs.iter().flatten() {
                super::gl::delete_program(gl, *p);
            }
            gl.delete_vertex_array(self.vao);
        }
        self.drop_half(gl);
    }

    fn drop_half(&mut self, gl: &glow::Context) {
        if let Some((_, h)) = self.half.take() {
            for (t, f) in h {
                unsafe {
                    gl.delete_framebuffer(f);
                    gl.delete_texture(t);
                }
            }
        }
    }

    fn half(&mut self, gl: &glow::Context, size: (i32, i32)) -> [Half; 2] {
        if let Some((s, h)) = self.half
            && s == size
        {
            return h;
        }
        self.drop_half(gl);
        let make = || unsafe {
            let t = super::gl::texture(gl, false);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R8 as i32, size.0, size.1, 0, glow::RED, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            let f = gl.create_framebuffer().expect("GL framebuffer");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
            (t, f)
        };
        let h = [make(), make()];
        self.half = Some((size, h));
        h
    }

    /// The passes over the 3D picture: `depth` the attachment (multisampled or not), `target`
    /// its size, `map` game to target pixels, `out` a framebuffer with only the picture's
    /// colour.
    /// `ao`: the occlusion, `sun`: the sun's shadow map (either may be off).
    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, gl: &glow::Context, depth: glow::Texture, ms: bool, target: (u32, u32), map: Map, out: glow::Framebuffer, ao: bool, sun: Option<&super::shadows::View>) {
        if !ao && sun.is_none() {
            return;
        }
        let (w, h) = (target.0 as i32, target.1 as i32);
        let hs = ((w + 1) / 2, (h + 1) / 2);
        let half = self.half(gl, hs);
        let Some((focal, centre)) = camera(target, map) else { return };
        let radius = tune("NSTRIKE_AO_RADIUS", RADIUS);
        let edge = 0.5 * radius;
        let v = ms as usize;
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            let kind = if ms { glow::TEXTURE_2D_MULTISAMPLE } else { glow::TEXTURE_2D };
            gl.bind_texture(kind, Some(depth));
            let common = |p: glow::Program| {
                gl.use_program(Some(p));
                let u = move |n: &'static str| super::gl::uniform(gl, p, n);
                gl.uniform_1_i32(u("gdepth").as_ref(), 0);
                gl.uniform_1_i32(u("ao").as_ref(), 1);
                // the shadow map's unit (a sampler of another type must not share unit 0)
                gl.uniform_1_i32(u("smap").as_ref(), 2);
                gl.uniform_2_i32(u("size").as_ref(), w, h);
                gl.uniform_2_f32(u("focal").as_ref(), focal.0, focal.1);
                gl.uniform_2_f32(u("centre").as_ref(), centre.0, centre.1);
                gl.uniform_1_f32(u("edge").as_ref(), edge);
                u
            };
            // the AO at half resolution
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(half[0].1));
            gl.viewport(0, 0, hs.0, hs.1);
            let u = common(self.progs[0][v]);
            gl.uniform_1_f32(u("radius").as_ref(), radius);
            gl.uniform_1_f32(u("max_px").as_ref(), h as f32 / 4.0);
            gl.uniform_1_i32(u("use_ao").as_ref(), ao as i32);
            // the sun's shadow: here (half resolution, blurred with the AO), or at full
            // resolution in the last pass (high quality: the map's detail is kept)
            let look = super::shadows::look();
            let full = look.full;
            let set_sun = |u: &dyn Fn(&'static str) -> Option<glow::UniformLocation>, on: bool| {
                gl.uniform_1_i32(u("use_sun").as_ref(), (on && sun.is_some()) as i32);
                gl.uniform_1_f32(u("sun_k").as_ref(), tune("NSTRIKE_SHADOW_STRENGTH", super::shadows::STRENGTH).clamp(0.0, 1.0));
                if let Some(v) = sun.filter(|_| on) {
                    gl.active_texture(glow::TEXTURE2);
                    gl.bind_texture(glow::TEXTURE_2D, Some(v.tex));
                    gl.uniform_1_i32(u("smap").as_ref(), 2);
                    gl.uniform_1_i32(u("staps").as_ref(), look.taps);
                    gl.uniform_1_f32(u("sstep").as_ref(), look.step);
                    gl.uniform_1_f32(u("sslope").as_ref(), tune("NSTRIKE_SHADOW_SLOPE", 1.0));
                    let [x, y, z] = v.axes;
                    gl.uniform_3_f32(u("sx").as_ref(), x[0], x[1], x[2]);
                    gl.uniform_3_f32(u("sy").as_ref(), y[0], y[1], y[2]);
                    gl.uniform_3_f32(u("sz").as_ref(), z[0], z[1], z[2]);
                    gl.uniform_4_f32(u("srect").as_ref(), v.rect[0], v.rect[1], v.rect[2], v.rect[3]);
                    gl.uniform_2_f32(u("sdepth").as_ref(), v.depth[0], v.depth[1]);
                    gl.active_texture(glow::TEXTURE0);
                }
            };
            set_sun(&u, !full);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            // blurred across, then down
            gl.active_texture(glow::TEXTURE1);
            for (from, to, dir) in [(0, 1, (1, 0)), (1, 0, (0, 1))] {
                gl.bind_texture(glow::TEXTURE_2D, Some(half[from].0));
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(half[to].1));
                let u = common(self.progs[1][v]);
                gl.uniform_2_i32(u("dir").as_ref(), dir.0, dir.1);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            // the picture times the AO
            gl.bind_texture(glow::TEXTURE_2D, Some(half[0].0));
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out));
            gl.viewport(0, 0, w, h);
            // the shadows alone are shown as the AO alone
            let show = match debug_view() {
                4 => 2,
                5 | 6 => 0,
                v => v,
            };
            if show == 0 {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::DST_COLOR, glow::ZERO);
            }
            let u = common(self.progs[2][v]);
            gl.uniform_1_f32(u("strength").as_ref(), if ao { tune("NSTRIKE_AO_STRENGTH", STRENGTH) } else { 1.0 });
            gl.uniform_1_i32(u("show").as_ref(), show);
            gl.active_texture(glow::TEXTURE1);
            set_sun(&u, full);
            gl.active_texture(glow::TEXTURE1);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.disable(glow::BLEND);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(kind, None);
            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }
}
