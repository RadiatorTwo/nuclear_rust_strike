//! Lighting in missions: the sun on the terrain's slopes, warm sunlight and cool shade, a sun
//! glint on the water, haze in the distance, contrast and saturation.
//!
//! The game lights its models by the sun (per face, Actor3D_UpdateSun_), but not the terrain:
//! a hill's sides are as bright as the plain. The terrain's heights are the game's height map
//! (Heights_GetTerrainHeight_, 0x45c24c): a byte per point at `[0x522eb0]`, rows of
//! `[0x51f07c] + 1` points, `[0x51f070] + 1` rows, a point every 256 units in x and z; the
//! height (byte & 0x7f) * 32, bit 0x80 water (where the game adds its swell). It is uploaded as
//! a texture (`Heights`; looked at again every `RECHECK` pictures) and filtered bilinearly, as
//! the game interpolates.
//!
//! Every pixel's place in the world comes from its depth (`ao.rs`) and the picture's camera
//! (`ao::view`): it is terrain where it lies on the height map (within a tolerance growing with
//! the slope), water where the map says so. The terrain's normal is the height map's gradient.
//!
//! Two passes in `glide`'s `post_3d`:
//! - `light`, after the AO and shadows, before the dynamic lights: the picture times a factor.
//!   On terrain the sun's angle to the slope against its angle to flat ground (a lit plain stays
//!   as bright as before, slopes toward the sun brighter, away darker); everywhere a warm tint
//!   where the sun shines and a cool one in shade and on slopes turned away (the shadow map's
//!   lookup, `shadows.rs`, when the shadows are on).
//! - `grade`, after the heat shimmer, before the bloom (the glint blooms): the picture is
//!   copied, a sun glint added on the water (waves made up in the shader, Blinn-Phong), haze
//!   mixed in by the depth (from the ground's at the picture's middle to its top edge's, at most `HAZE_MAX`:
//!   the camera is far and narrow, the depth's spread small), then contrast and saturation.
//!
//! Settings (F10, Lighting page: a switch and a percentage each): `sun_light`, `sun_tint`, `water_glint`, `haze`,
//! `contrast`, `saturation` (`NSTRIKE_SUN`, `NSTRIKE_SUN_TINT`, `NSTRIKE_GLINT`, `NSTRIKE_HAZE`,
//! `NSTRIKE_CONTRAST`, `NSTRIKE_SATURATION`). `NSTRIKE_GBUFFER=sun`: red terrain, blue water,
//! green the sun's factor (half).

use super::ao;
use super::gl::compile;
use glow::HasContext;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The settings in percent (contrast and saturation: 100 unchanged).
static SUN: AtomicU32 = AtomicU32::new(0);
static TINT: AtomicU32 = AtomicU32::new(0);
static GLINT: AtomicU32 = AtomicU32::new(0);
static HAZE: AtomicU32 = AtomicU32::new(0);
static CONTRAST: AtomicU32 = AtomicU32::new(100);
static SATURATION: AtomicU32 = AtomicU32::new(100);
/// Each setting's switch (bit `Knob as u32`).
static ON: AtomicU32 = AtomicU32::new(0);

/// A setting of this module.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Knob {
    Sun,
    Tint,
    Glint,
    Haze,
    Contrast,
    Saturation,
}

impl Knob {
    fn cell(self) -> &'static AtomicU32 {
        match self {
            Knob::Sun => &SUN,
            Knob::Tint => &TINT,
            Knob::Glint => &GLINT,
            Knob::Haze => &HAZE,
            Knob::Contrast => &CONTRAST,
            Knob::Saturation => &SATURATION,
        }
    }

    /// The values offered (`settings`).
    pub fn choices(self) -> &'static [u32] {
        match self {
            Knob::Contrast | Knob::Saturation => crate::settings::GRADE_CHOICES,
            _ => crate::settings::PERCENT_CHOICES,
        }
    }

    pub fn get(self) -> u32 {
        self.cell().load(Relaxed)
    }

    /// The menu's Lighting page: saved, used from the next picture on.
    pub fn set(self, v: u32) {
        crate::settings::update(|s| *self.field(s) = v);
        self.cell().store(v, Relaxed);
    }

    /// Switched on.
    pub fn on(self) -> bool {
        ON.load(Relaxed) & (1 << self as u32) != 0
    }

    /// The menu's Lighting page: saved, used from the next picture on.
    pub fn set_on(self, on: bool) {
        crate::settings::update(|s| *self.switch(s) = on);
        self.store_on(on);
    }

    fn store_on(self, on: bool) {
        let bit = 1 << self as u32;
        if on {
            ON.fetch_or(bit, Relaxed);
        } else {
            ON.fetch_and(!bit, Relaxed);
        }
    }

    fn switch(self, s: &mut crate::settings::Settings) -> &mut bool {
        match self {
            Knob::Sun => &mut s.sun_light_on,
            Knob::Tint => &mut s.sun_tint_on,
            Knob::Glint => &mut s.water_glint_on,
            Knob::Haze => &mut s.haze_on,
            Knob::Contrast => &mut s.contrast_on,
            Knob::Saturation => &mut s.saturation_on,
        }
    }

    fn field(self, s: &mut crate::settings::Settings) -> &mut u32 {
        match self {
            Knob::Sun => &mut s.sun_light,
            Knob::Tint => &mut s.sun_tint,
            Knob::Glint => &mut s.water_glint,
            Knob::Haze => &mut s.haze,
            Knob::Contrast => &mut s.contrast,
            Knob::Saturation => &mut s.saturation,
        }
    }

    /// In effect: the value, or (switched off) none (contrast and saturation unchanged).
    fn k(self) -> f32 {
        match (self.on(), self) {
            (true, _) => self.get() as f32 / 100.0,
            (false, Knob::Contrast | Knob::Saturation) => 1.0,
            (false, _) => 0.0,
        }
    }
}

/// At start: the settings.
pub fn init() {
    let mut s = crate::settings::get();
    for k in [Knob::Sun, Knob::Tint, Knob::Glint, Knob::Haze, Knob::Contrast, Knob::Saturation] {
        k.cell().store(*k.field(&mut s), Relaxed);
        k.store_on(*k.switch(&mut s));
    }
}

/// The first pass has work.
fn light_on() -> bool {
    Knob::Sun.k() > 0.0 || Knob::Tint.k() > 0.0
}

/// The second pass has work.
fn grade_on() -> bool {
    Knob::Glint.k() > 0.0 || Knob::Haze.k() > 0.0 || Knob::Contrast.k() != 1.0 || Knob::Saturation.k() != 1.0
}

/// Either pass needs the depth.
pub fn enabled() -> bool {
    light_on() || grade_on()
}

/// Haze at 100% at the picture's far edge.
const HAZE_MAX: f32 = 0.45;
/// Light from the sky on terrain turned away from the sun (share of a slope facing it).
const AMBIENT: f32 = 0.25;
/// The height map is compared with the guest's every so many pictures.
const RECHECK: u32 = 30;

/// The height map's place: points, a row's length, rows.
const MAP: u32 = 0x522eb0;
const ROW_LAST: u32 = 0x51f07c;
const ROWS_LAST: u32 = 0x51f070;
/// The light's direction in the world (away from the sun, y up; 3 x i16).
const SUN_WORLD: u32 = 0x503f28;

/// The height map on the GPU: RG8, R height * 2 (0..254), G water.
struct Heights {
    tex: glow::Texture,
    /// what it was made from: base, row length, rows, the bytes
    from: (u32, u32, u32),
    raw: Vec<u8>,
    count: u32,
}

impl Heights {
    /// The guest's height map now: (base, row length, rows), None when there is none.
    fn place() -> Option<(u32, u32, u32)> {
        let m = super::mem();
        let (base, w, h) = (m.rd32(MAP), m.rd32(ROW_LAST).wrapping_add(1), m.rd32(ROWS_LAST).wrapping_add(1));
        (base != 0 && (2..=8192).contains(&w) && (2..=8192).contains(&h)).then_some((base, w, h))
    }

    /// Up to date (made or uploaded anew when the guest's changed); None without a map.
    fn update(this: &mut Option<Heights>, gl: &glow::Context) -> Option<(glow::Texture, (u32, u32))> {
        let at = Self::place()?;
        let m = super::mem();
        if let Some(h) = this.as_mut() {
            h.count += 1;
            if h.from == at && h.count % RECHECK != 0 {
                return Some((h.tex, (at.1, at.2)));
            }
        }
        let (base, w, rows) = at;
        let n = (w * rows) as usize;
        let mut raw = vec![0u8; n];
        for (k, b) in raw.iter_mut().enumerate() {
            *b = m.rd8(base + k as u32);
        }
        let h = this.get_or_insert_with(|| Heights { tex: super::gl::texture(gl, true), from: (0, 0, 0), raw: Vec::new(), count: 0 });
        if h.from != at || h.raw != raw {
            let rg: Vec<u8> = raw.iter().flat_map(|&b| [(b & 0x7f) * 2, if b & 0x80 != 0 { 255 } else { 0 }]).collect();
            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(h.tex));
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RG8 as i32, w as i32, rows as i32, 0, glow::RG, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&rg)));
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            h.from = at;
            h.raw = raw;
        }
        Some((h.tex, (w, rows)))
    }

    /// The ground's height at a world place (bilinear, as the game), None off the map.
    fn height(&self, x: f32, z: f32) -> Option<f32> {
        let (_, w, rows) = self.from;
        let (gx, gz) = (x / 256.0, z / 256.0);
        if !(gx >= 0.0 && gz >= 0.0 && gx < (w - 1) as f32 && gz < (rows - 1) as f32) {
            return None;
        }
        let (i, j) = (gx as usize, gz as usize);
        let (fx, fz) = (gx - i as f32, gz - j as f32);
        let h = |i: usize, j: usize| (self.raw.get(j * w as usize + i).copied().unwrap_or(0) & 0x7f) as f32 * 32.0;
        let a = h(i, j) + (h(i + 1, j) - h(i, j)) * fx;
        let b = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * fx;
        Some(a + (b - a) * fz)
    }

    /// The depth of the ground seen at the picture's row `sy` (game pixels; where the ray meets
    /// the height map), for the haze: steady, unlike the depth of a pixel (the rotor turns over
    /// the middle).
    fn ground_depth(&self, v: &ao::View, sy: f32) -> Option<f32> {
        // the ray in camera space (0, dy, 1) turned into the world
        let dy = (sy - v.centre.1) / v.focal.1;
        let r = &v.rot;
        let f = [r[3] * dy + r[6], r[4] * dy + r[7], r[5] * dy + r[8]];
        if f[1] > -0.02 {
            return None;
        }
        let c = v.cam.map(|c| c as f32);
        let mut t = (c[1] - self.height(c[0], c[2]).unwrap_or(0.0)) / -f[1];
        for _ in 0..4 {
            let h = self.height(c[0] + f[0] * t, c[2] + f[2] * t).unwrap_or(0.0);
            t = (c[1] - h) / -f[1];
        }
        (t > 0.0).then_some(t)
    }
}

/// GLSL after `ao::COMMON`: the world and the height map.
const WORLD: &str = r#"
uniform sampler2D heights;
uniform vec2 hsize;       // points in x and z
uniform mat3 rot;         // world to the game's camera space (rows), y down
uniform vec3 cam;         // the camera in the world
uniform vec3 to_sun;      // in the world, unit
// a pixel's view place (y up) in the world
vec3 world(vec3 p) {
    return cam + transpose(rot) * vec3(p.x, -p.y, p.z);
}
// the world to the shaders' view space (directions)
vec3 to_view(vec3 d) {
    vec3 c = rot * d;
    return vec3(c.x, -c.y, c.z);
}
vec2 H(vec2 xz) {
    vec2 t = texture(heights, (xz / 256.0 + 0.5) / hsize).rg;
    return vec2(t.r * 255.0 * 16.0, t.g);
}
// at a world place: terrain (0..1), water (0..1), the terrain's normal
void ground(vec3 w, out float terrain, out float water, out vec3 n) {
    vec2 xz = w.xz;
    vec2 c = H(xz);
    float hx = H(xz + vec2(256.0, 0.0)).r - H(xz - vec2(256.0, 0.0)).r;
    float hz = H(xz + vec2(0.0, 256.0)).r - H(xz - vec2(0.0, 256.0)).r;
    n = normalize(vec3(-hx / 512.0, 1.0, -hz / 512.0));
    vec2 g = xz / 256.0;
    bool inside = all(greaterThanEqual(g, vec2(0.0))) && all(lessThanEqual(g, hsize - 1.0));
    // the game's triangles are not the bilinear surface: more room where it is steep
    float tol = 40.0 + 0.5 * max(abs(hx), abs(hz));
    float dy = abs(w.y - c.r);
    water = inside ? c.g * (1.0 - smoothstep(250.0, 400.0, dy)) : 0.0;
    terrain = inside ? (1.0 - smoothstep(tol, 2.0 * tol, dy)) * (1.0 - water) : 0.0;
}
"#;

const LIGHT_FS: &str = r#"
uniform float sun_k;       // the slopes' light, 0..1
uniform float tint_k;      // warm sun, cool shade, 0..1
uniform float ambient;
uniform int use_sun;       // the shadow map
uniform int show;
out vec4 o;
void main() {
    ivec2 q = ivec2(gl_FragCoord.xy);
    float z = G(q).r;
    if (z <= 0.0) { o = vec4(1.0); return; }
    vec3 p = P(vec2(q), z);
    float terrain, water;
    vec3 n;
    ground(world(p), terrain, water, n);
    // the height map is gentle (the island rises a few dozen units a cell): the strength
    // steepens the relief too, up to 4 times at 100%
    n = normalize(vec3(n.x * (1.0 + 3.0 * sun_k), n.y, n.z * (1.0 + 3.0 * sun_k)));
    // the slope against flat ground
    float ndl = dot(n, to_sun), flat_ = max(to_sun.y, 0.1);
    float d = (ambient + (1.0 - ambient) * max(ndl, 0.0)) / (ambient + (1.0 - ambient) * flat_);
    d = clamp(mix(1.0, d, sun_k * terrain), 0.25, 1.9);
    // how much sun reaches it
    float lit = mix(1.0, clamp(ndl / flat_, 0.0, 1.0), terrain);
    if (use_sun != 0) lit *= 1.0 - shadow(p, N(q, z, p, 1));
    // sun brighter and warm, shade darker and a little blue (a bluer shade at the same
    // brightness only turned the picture grey)
    vec3 warm = vec3(1.0) + tint_k * vec3(0.3, 0.16, -0.04);
    vec3 cool = (1.0 - 0.25 * tint_k) * (vec3(1.0) + tint_k * vec3(-0.12, -0.02, 0.18));
    if (show != 0) { o = vec4(terrain, 0.5 * d, water, 1.0); return; }
    o = vec4(d * mix(cool, warm, lit), 1.0);
}
"#;

const GRADE_FS: &str = r#"
uniform sampler2D picture;
uniform float glint_k, haze_k, contrast, saturation, t;
uniform vec2 zr;           // the ground's depth at the picture's middle and top edge
uniform vec3 haze_rgb;
out vec4 o;
// waves: the surface's slope in x and z at a world place
vec2 waves(vec2 xz) {
    vec2 s = vec2(0.0);
    vec4 dirs[4] = vec4[4](vec4(1.0, 0.3, 0.011, 1.3), vec4(-0.4, 1.0, 0.017, 1.7), vec4(0.7, -0.8, 0.029, 2.3), vec4(-0.9, -0.2, 0.047, 3.1));
    for (int i = 0; i < 4; i++) {
        vec2 dir = normalize(dirs[i].xy);
        float k = dirs[i].z, ph = dot(dir, xz) * k + t * dirs[i].w;
        s += dir * cos(ph) * (0.16 / (1.0 + float(i) * 0.6));
    }
    return s;
}
void main() {
    ivec2 q = ivec2(gl_FragCoord.xy);
    vec3 c = texelFetch(picture, q, 0).rgb;
    float z = G(q).r;
    if (z > 0.0) {
        vec3 p = P(vec2(q), z);
        vec3 w = world(p);
        if (glint_k > 0.0) {
            float terrain, water;
            vec3 n;
            ground(w, terrain, water, n);
            if (water > 0.0) {
                vec2 s = waves(w.xz);
                vec3 wn = normalize(vec3(-s.x, 1.0, -s.y));
                vec3 v = normalize(cam - w);
                vec3 h = normalize(v + to_sun);
                float nh = max(dot(wn, h), 0.0);
                float spec = pow(nh, 90.0) * 0.7 + pow(nh, 700.0) * 2.5;
                // the waves lit by the sun (seen from anywhere), and its glint (toward it)
                float wave = dot(wn, to_sun) - to_sun.y;
                c *= 1.0 + glint_k * water * 1.6 * wave;
                c += glint_k * water * spec * vec3(1.0, 0.93, 0.8);
            }
        }
        if (haze_k > 0.0) {
            c = mix(c, haze_rgb, haze_k * smoothstep(0.85 * zr.x, zr.y, z));
        }
    }
    // contrast about the picture's mid grey of the luminance (colours kept, no clipping to
    // white), then saturation as vibrance: dull colours gain more
    float l = dot(c, vec3(0.299, 0.587, 0.114));
    float lc = clamp((l - 0.4) * contrast + 0.4, 0.0, 1.0);
    c *= lc / max(l, 1e-4);
    l = lc;
    float sat = max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b);
    c = mix(vec3(l), c, 1.0 + (saturation - 1.0) * (1.5 - sat));
    o = vec4(clamp(c, 0.0, 1.0), 1.0);
}
"#;

/// The passes' programs ([pass][multisampled]), the height map, the picture's copy.
pub struct Sunlight {
    progs: [[glow::Program; 2]; 2],
    vao: glow::VertexArray,
    heights: Option<Heights>,
    copy: Option<((u32, u32), glow::Texture, glow::Framebuffer)>,
    start: std::time::Instant,
}

/// The picture's camera, as the shaders take it.
struct Camera {
    focal: (f32, f32),
    centre: (f32, f32),
    view: ao::View,
    to_sun: [f32; 3],
}

impl Sunlight {
    pub fn new(gl: &glow::Context) -> Sunlight {
        let prog = |fs: &str, ms: bool| compile(gl, ao::VS, &format!("{}{}{}{WORLD}{fs}", if ms { "#define MS\n" } else { "" }, ao::COMMON, super::shadows::GLSL));
        let progs = [LIGHT_FS, GRADE_FS].map(|fs| [prog(fs, false), prog(fs, true)]);
        let vao = unsafe { gl.create_vertex_array().expect("GL vertex array") };
        Sunlight { progs, vao, heights: None, copy: None, start: std::time::Instant::now() }
    }

    pub fn delete(&mut self, gl: &glow::Context) {
        unsafe {
            for p in self.progs.iter().flatten() {
                super::gl::delete_program(gl, *p);
            }
            gl.delete_vertex_array(self.vao);
            if let Some(h) = self.heights.take() {
                gl.delete_texture(h.tex);
            }
            if let Some((_, t, f)) = self.copy.take() {
                gl.delete_framebuffer(f);
                gl.delete_texture(t);
            }
        }
    }

    fn camera(target: (u32, u32), map: ao::Map) -> Option<Camera> {
        let (focal, centre) = ao::camera(target, map)?;
        let view = ao::view()?;
        let m = super::mem();
        let s = [0, 1, 2].map(|k| -(m.rd16(SUN_WORLD + 2 * k) as i16 as f32));
        let n = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
        let to_sun = if n > 0.0 { s.map(|c| c / n) } else { [0.577; 3] };
        Some(Camera { focal, centre, view, to_sun })
    }

    /// The uniforms both passes share; the depth on unit 0, the height map on unit 3.
    #[allow(clippy::too_many_arguments)]
    unsafe fn common(&self, gl: &glow::Context, p: glow::Program, depth: glow::Texture, ms: bool, target: (u32, u32), cam: &Camera, heights: (glow::Texture, (u32, u32))) {
        unsafe {
            gl.use_program(Some(p));
            let u = |n: &'static str| super::gl::uniform(gl, p, n);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(if ms { glow::TEXTURE_2D_MULTISAMPLE } else { glow::TEXTURE_2D }, Some(depth));
            gl.uniform_1_i32(u("gdepth").as_ref(), 0);
            gl.active_texture(glow::TEXTURE3);
            gl.bind_texture(glow::TEXTURE_2D, Some(heights.0));
            gl.uniform_1_i32(u("heights").as_ref(), 3);
            gl.uniform_1_i32(u("smap").as_ref(), 2);
            gl.uniform_2_f32(u("hsize").as_ref(), heights.1.0 as f32, heights.1.1 as f32);
            gl.uniform_2_i32(u("size").as_ref(), target.0 as i32, target.1 as i32);
            gl.uniform_2_f32(u("focal").as_ref(), cam.focal.0, cam.focal.1);
            gl.uniform_2_f32(u("centre").as_ref(), cam.centre.0, cam.centre.1);
            // GLSL's mat3 by columns: the rows given transposed
            gl.uniform_matrix_3_f32_slice(u("rot").as_ref(), true, &cam.view.rot);
            let c = cam.view.cam;
            gl.uniform_3_f32(u("cam").as_ref(), c[0] as f32, c[1] as f32, c[2] as f32);
            gl.uniform_3_f32(u("to_sun").as_ref(), cam.to_sun[0], cam.to_sun[1], cam.to_sun[2]);
            gl.active_texture(glow::TEXTURE0);
        }
    }

    /// The first pass: the picture in `out` times the sun's factor. `sun` the shadow map.
    #[allow(clippy::too_many_arguments)]
    pub fn light(&mut self, gl: &glow::Context, depth: glow::Texture, ms: bool, target: (u32, u32), map: ao::Map, out: glow::Framebuffer, sun: Option<&super::shadows::View>) {
        let show = ao::debug_view() == 6;
        if !light_on() && !show || !matches!(ao::debug_view(), 0 | 5 | 6) {
            return;
        }
        let Some(cam) = Self::camera(target, map) else { return };
        let Some(heights) = Heights::update(&mut self.heights, gl) else { return };
        let p = self.progs[0][ms as usize];
        unsafe {
            self.common(gl, p, depth, ms, target, &cam, heights);
            let u = |n: &'static str| super::gl::uniform(gl, p, n);
            gl.uniform_1_f32(u("sun_k").as_ref(), Knob::Sun.k());
            gl.uniform_1_f32(u("tint_k").as_ref(), Knob::Tint.k());
            gl.uniform_1_f32(u("ambient").as_ref(), ao::tune("NSTRIKE_SUN_AMBIENT", AMBIENT));
            gl.uniform_1_i32(u("show").as_ref(), show as i32);
            let shadowed = sun.filter(|_| Knob::Tint.get() > 0);
            gl.uniform_1_i32(u("use_sun").as_ref(), shadowed.is_some() as i32);
            if let Some(v) = shadowed {
                let look = super::shadows::look();
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, Some(v.tex));
                gl.uniform_1_i32(u("staps").as_ref(), look.taps);
                gl.uniform_1_f32(u("sstep").as_ref(), look.step);
                let [x, y, z] = v.axes;
                gl.uniform_3_f32(u("sx").as_ref(), x[0], x[1], x[2]);
                gl.uniform_3_f32(u("sy").as_ref(), y[0], y[1], y[2]);
                gl.uniform_3_f32(u("sz").as_ref(), z[0], z[1], z[2]);
                gl.uniform_4_f32(u("srect").as_ref(), v.rect[0], v.rect[1], v.rect[2], v.rect[3]);
                gl.uniform_2_f32(u("sdepth").as_ref(), v.depth[0], v.depth[1]);
                gl.active_texture(glow::TEXTURE0);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out));
            gl.viewport(0, 0, target.0 as i32, target.1 as i32);
            gl.disable(glow::SCISSOR_TEST);
            if show {
                gl.disable(glow::BLEND);
            } else {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::DST_COLOR, glow::ZERO);
            }
            gl.bind_vertex_array(Some(self.vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            self.unbind(gl);
        }
    }

    unsafe fn unbind(&self, gl: &glow::Context) {
        unsafe {
            gl.disable(glow::BLEND);
            for unit in [glow::TEXTURE3, glow::TEXTURE2, glow::TEXTURE1] {
                gl.active_texture(unit);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_texture(glow::TEXTURE_2D_MULTISAMPLE, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }

    fn copy(&mut self, gl: &glow::Context, target: (u32, u32)) -> (glow::Texture, glow::Framebuffer) {
        if let Some((size, t, f)) = self.copy
            && size == target
        {
            return (t, f);
        }
        unsafe {
            if let Some((_, t, f)) = self.copy.take() {
                gl.delete_framebuffer(f);
                gl.delete_texture(t);
            }
            let t = super::gl::texture(gl, false);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, target.0 as i32, target.1 as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            let f = gl.create_framebuffer().expect("GL framebuffer");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.copy = Some((target, t, f));
            (t, f)
        }
    }

    /// The second pass over the picture in `out`: glint, haze, contrast, saturation.
    pub fn grade(&mut self, gl: &glow::Context, depth: glow::Texture, ms: bool, target: (u32, u32), map: ao::Map, out: glow::Framebuffer) {
        if !grade_on() || !matches!(ao::debug_view(), 0 | 5) {
            return;
        }
        let Some(cam) = Self::camera(target, map) else { return };
        let Some(heights) = Heights::update(&mut self.heights, gl) else { return };
        let (w, h) = (target.0 as i32, target.1 as i32);
        let (copy, copy_fbo) = self.copy(gl, target);
        let p = self.progs[1][ms as usize];
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(copy_fbo));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            self.common(gl, p, depth, ms, target, &cam, heights);
            let u = |n: &'static str| super::gl::uniform(gl, p, n);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(copy));
            gl.uniform_1_i32(u("picture").as_ref(), 1);
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_f32(u("glint_k").as_ref(), Knob::Glint.k());
            // from the middle's ground on, full at the top edge's (none seen there: twice the middle's)
            let zc = self.heights.as_ref().and_then(|h| {
                let mid = h.ground_depth(&cam.view, cam.view.centre.1)?;
                let top = h.ground_depth(&cam.view, 0.0).filter(|&t| t > mid * 1.05).unwrap_or(2.0 * mid);
                Some((mid, top))
            });
            if std::env::var_os("NSTRIKE_SUN_LOG").is_some() {
                static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
                let mut l = LAST.lock().unwrap();
                if l.is_none_or(|t| t.elapsed().as_secs() >= 2) {
                    *l = Some(std::time::Instant::now());
                    let r = &cam.view.rot;
                    super::log!("sunlight: zc {zc:?} cam {:?} axis ({:.2}, {:.2}, {:.2}) sun {:?} map {:?} on {:#x} sun {} tint {} haze {}", cam.view.cam, r[6], r[7], r[8], cam.to_sun, self.heights.as_ref().map(|h| h.from), ON.load(Relaxed), Knob::Sun.k(), Knob::Tint.k(), Knob::Haze.k());
                }
            }
            gl.uniform_1_f32(u("haze_k").as_ref(), if zc.is_some() { Knob::Haze.k() * HAZE_MAX } else { 0.0 });
            let (mid, top) = zc.unwrap_or((1.0, 2.0));
            gl.uniform_2_f32(u("zr").as_ref(), mid, top);
            gl.uniform_3_f32(u("haze_rgb").as_ref(), 0.62, 0.72, 0.86);
            gl.uniform_1_f32(u("contrast").as_ref(), Knob::Contrast.k());
            gl.uniform_1_f32(u("saturation").as_ref(), Knob::Saturation.k());
            gl.uniform_1_f32(u("t").as_ref(), self.start.elapsed().as_secs_f32() % 1000.0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out));
            gl.viewport(0, 0, w, h);
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(Some(self.vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            self.unbind(gl);
        }
    }
}
