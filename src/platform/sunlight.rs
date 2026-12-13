//! Lighting in missions (PBR): the game's solid 3D primitives are drawn as their surfaces'
//! own colour (`glide`: the texture without the game's lighting, `albedo`), this pass lights
//! them: the sun (Lambert diffuse, GGX specular, the shadow map), a hemispheric sky, Fresnel's
//! sky reflection on water.
//!
//! The game lights its models by the sun (per face, Actor3D_UpdateSun_), but not the terrain.
//! The terrain's heights are the game's height map (Heights_GetTerrainHeight_, 0x45c24c): a
//! byte per point at `[0x522eb0]`, rows of `[0x51f07c] + 1` points, `[0x51f070] + 1` rows, a
//! point every 256 units in x and z; the height (byte & 0x7f) * 32, bit 0x80 water. It is
//! uploaded as a texture (`Heights`; looked at again every `RECHECK` pictures) and tells
//! terrain from water.
//!
//! Every pixel's place in the world comes from its depth (`ao.rs`) and the picture's camera
//! (`ao::view`); its normal and material from the primitive drawn there (depth attachment).
//!
//! Settings (F10, Lighting page: a switch and a percentage each): `sun_light`, `sun_tint`
//! (`NSTRIKE_SUN`, `NSTRIKE_SUN_TINT`). `NSTRIKE_GBUFFER=sun`: red terrain, blue water, green
//! the light against the albedo (half).

use super::ao;
use super::gl::compile;
use glow::HasContext;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The settings in percent.
static SUN: AtomicU32 = AtomicU32::new(0);
static TINT: AtomicU32 = AtomicU32::new(0);
/// Each setting's switch (bit `Knob as u32`).
static ON: AtomicU32 = AtomicU32::new(0);

/// A setting of this module.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Knob {
    Sun,
    Tint,
}

impl Knob {
    fn cell(self) -> &'static AtomicU32 {
        match self {
            Knob::Sun => &SUN,
            Knob::Tint => &TINT,
        }
    }

    /// The values offered (`settings`).
    pub fn choices(self) -> &'static [u32] {
        crate::settings::PERCENT_CHOICES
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
        }
    }

    fn field(self, s: &mut crate::settings::Settings) -> &mut u32 {
        match self {
            Knob::Sun => &mut s.sun_light,
            Knob::Tint => &mut s.sun_tint,
        }
    }

    /// In effect: the value, or (switched off) none.
    fn k(self) -> f32 {
        if self.on() { self.get() as f32 / 100.0 } else { 0.0 }
    }
}

/// At start: the settings. Left out of the menus for now (2026-12-13): off unless
/// `NSTRIKE_SUN` / `NSTRIKE_SUN_TINT` switch them on (the file's switches are not read).
pub fn init() {
    let mut s = crate::settings::get();
    for (k, var) in [(Knob::Sun, "NSTRIKE_SUN"), (Knob::Tint, "NSTRIKE_SUN_TINT")] {
        k.cell().store(*k.field(&mut s), Relaxed);
        k.store_on(std::env::var_os(var).is_some() && *k.switch(&mut s));
    }
}

/// The pass has work.
fn light_on() -> bool {
    Knob::Sun.k() > 0.0 || Knob::Tint.k() > 0.0
}

/// The sun's shadow is applied here, to the sun's light only (not the AO pass's darkening).
pub fn takes_shadow() -> bool {
    Knob::Sun.k() > 0.0
}

/// The game's solid 3D primitives are drawn as their surfaces' own colour (texture without the
/// game's lighting): the light pass lights them itself.
pub fn albedo() -> bool {
    light_on() && matches!(ao::debug_view(), 0 | 5) && Heights::place().is_some()
}

/// The pass needs the depth.
pub fn enabled() -> bool {
    light_on()
}

/// Light from the sky against the sun's.
const AMBIENT: f32 = 0.3;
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
// the terrain's smooth normal (Gouraud, `glide`'s depth attachment b, a: octahedron), view
// space; 0 where none
vec3 GN(ivec2 q) {
    vec2 e = texelFetch(gdepth, clamp(q, ivec2(0), size - 1), 0).ba;
    if (e.x > 2.0) return vec3(0.0);
    vec3 n = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(n.yx)) * vec2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    return normalize(n);
}
// the material the primitive drawn there gave (`glide`: g negative): a model is neither
// terrain nor water (a helicopter low over the water lies within the map's tolerance), the
// terrain is terrain or water
void material(ivec2 q, inout float terrain, inout float water) {
    float mat = -G(q).g;
    if (mat > 1.5) {
        terrain = 0.0;
        water = 0.0;
    } else if (mat > 0.5) {
        terrain = 1.0 - water;
    }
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
uniform sampler2D picture; // the picture before this pass (and before the AO)
uniform float sun_k;       // the lighting's strength: 0 the surfaces' own colour, 1 lit whole
uniform float tint_k;      // warm sun, cool sky, 0..1
uniform float ambient;     // the sky's share of the light on flat ground in the sun
uniform int use_sun;       // the shadow map
uniform int show;
out vec4 o;
const float PI = 3.14159265;// GGX: the microfacets' distribution, the visibility (Smith, Schlick's k; 1 / (4 nl nv)
// included), Fresnel (Schlick)
float D_ggx(float nh, float a) {
    float a2 = a * a, d = nh * nh * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}
float V_smith(float nl, float nv, float a) {
    float k = 0.5 * a;
    return 0.25 / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
}
float F_schlick(float c, float f0) { return f0 + (1.0 - f0) * pow(1.0 - c, 5.0); }
void main() {
    ivec2 q = ivec2(gl_FragCoord.xy);
    float z = G(q).r;
    vec3 c = texelFetch(picture, q, 0).rgb;
    if (z <= 0.0) { o = vec4(c, 1.0); return; }
    vec3 p = P(vec2(q), z);
    float terrain, water;
    vec3 n;
    ground(world(p), terrain, water, n);
    material(q, terrain, water);
    // the normal: a primitive's own where drawn (terrain: the grid's smooth ones, models: their
    // faces'), else the depth's (on terrain over a few pixels: the triangles' facets evened out)
    vec3 gn = GN(q);
    bool own = dot(gn, gn) > 0.5;
    vec3 nv = own ? gn : N(q, z, p, 1);
    vec3 nt = nv;
    if (!own) {
        int sw = max(2, size.y / 200);
        nt = normalize(N(q, z, p, sw) + N(q, z, p, 2 * sw));
    }
    vec3 upv = to_view(vec3(0.0, 1.0, 0.0));
    vec3 nb = normalize(mix(mix(nv, upv, water), nt, terrain));
    // the surface: the game's solid 3D primitives are drawn as their own colour (`glide`:
    // texture without the game's lighting), here made linear
    vec3 alb = pow(max(c, 0.0), vec3(2.2));
    float rough = mix(mix(0.5, 0.9, terrain), 0.08, water);
    float f0 = mix(0.04, 0.02, water);
    vec3 sv = to_view(to_sun);
    vec3 v = normalize(-p);
    vec3 h = normalize(v + sv);
    float nl = max(dot(nb, sv), 0.0), nvd = max(dot(nb, v), 1e-3);
    float nh = max(dot(nb, h), 0.0), vh = max(dot(v, h), 0.0);
    float up = dot(nb, upv);
    float lit = 1.0;
    if (use_sun != 0) {
        // the shadow terminator: on steep ground a triangle may face away from the sun while the
        // smooth normal it is lit by still sees it; its own mountain then shadowed it whole,
        // black triangles with sharp edges among lit ones (2026-11-30; moving the lookup toward
        // the sun by a grid cell did not reach past the mountain). A face turned from the sun
        // takes no shadow (as before the smooth normals: its light is the smooth normal's),
        // faded in over the face's own angle to the sun.
        vec3 ng = own ? N(q, z, p, 1) : nv;
        lit = 1.0 - shadow(p, nv, ng) * smoothstep(-0.1, 0.2, dot(ng, sv));
    }
    // the light: the sun (warm) and the sky from above (cool; a little
    // of the ground's colour from below)
    vec3 sunc = mix(vec3(1.0), vec3(1.0, 0.92, 0.78), tint_k);
    vec3 skyc = mix(vec3(1.0), vec3(0.62, 0.78, 1.12), tint_k) * ambient;
    vec3 groundc = mix(vec3(1.0), vec3(0.55, 0.5, 0.4), tint_k) * ambient * 0.35;
    vec3 hemi = mix(groundc, skyc, 0.5 + 0.5 * clamp(up, -1.0, 1.0));
    float a = rough * rough;
    float fs = F_schlick(vh, f0);
    float spec = D_ggx(nh, a) * V_smith(nl, nvd, a) * fs * PI;
    // the sun's light: diffuse (not what the surface reflects) and specular
    vec3 direct = sunc * nl * lit * (alb * (1.0 - fs) + spec);
    // the sky: diffuse, and on water its reflection by Fresnel
    float fv = F_schlick(nvd, f0) * water;
    vec3 sky = hemi * alb * (1.0 - fv) + fv * skyc * 1.6;
    vec3 lin = direct + sky;
    // flat ground in the sun as bright as the game drew it (a little brighter)
    float flat_ = max(to_sun.y, 0.1);
    lin *= 1.1 / (flat_ + ambient);
    // the strength: between the surfaces' own colour (unlit) and the lit one, evenly (the
    // sun's share alone hardly showed: the normalisation took most of it back)
    lin = mix(alb, lin, sun_k);
    // bounded: the water's glint (roughness 0.08) reached beyond half floats' range at single
    // pixels; infinity turned NaN in later passes and the bloom spread it into a black square
    if (any(isnan(lin)) || any(isinf(lin))) lin = alb;
    lin = clamp(lin, 0.0, 16.0);
    if (show != 0) { o = vec4(0.3 * terrain, 0.5 * dot(lin / max(alb, 1e-3), vec3(0.333)), 0.3 * water, 1.0); return; }
    o = vec4(pow(lin, vec3(1.0 / 2.2)), 1.0);
}
"#;

/// The pass's programs ([multisampled]), the height map, the picture's copy.
pub struct Sunlight {
    progs: [glow::Program; 2],
    vao: glow::VertexArray,
    heights: Option<Heights>,
    copy: Option<((u32, u32), glow::Texture, glow::Framebuffer)>,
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
        let progs = [prog(LIGHT_FS, false), prog(LIGHT_FS, true)];
        let vao = unsafe { gl.create_vertex_array().expect("GL vertex array") };
        Sunlight { progs, vao, heights: None, copy: None }
    }

    pub fn delete(&mut self, gl: &glow::Context) {
        unsafe {
            for p in self.progs.iter() {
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
        let p = self.progs[ms as usize];
        let (w, h) = (target.0 as i32, target.1 as i32);
        let (copy, copy_fbo) = self.copy(gl, target);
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
            gl.uniform_1_f32(u("sun_k").as_ref(), Knob::Sun.k());
            gl.uniform_1_f32(u("tint_k").as_ref(), Knob::Tint.k());
            gl.uniform_1_f32(u("ambient").as_ref(), ao::tune("NSTRIKE_SUN_AMBIENT", AMBIENT));
            gl.uniform_1_i32(u("show").as_ref(), show as i32);
            let shadowed = sun.filter(|_| takes_shadow());
            gl.uniform_1_i32(u("use_sun").as_ref(), shadowed.is_some() as i32);
            if let Some(v) = shadowed {
                let look = super::shadows::look();
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, Some(v.tex));
                gl.uniform_1_i32(u("staps").as_ref(), look.taps);
                gl.uniform_1_f32(u("sstep").as_ref(), look.step);
                gl.uniform_1_f32(u("sslope").as_ref(), ao::tune("NSTRIKE_SHADOW_SLOPE", 1.0));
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
            // the picture is read from the copy and written whole
            gl.disable(glow::BLEND);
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
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA16F as i32, target.0 as i32, target.1 as i32, 0, glow::RGBA, glow::HALF_FLOAT, glow::PixelUnpackData::Slice(None));
            let f = gl.create_framebuffer().expect("GL framebuffer");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.copy = Some((target, t, f));
            (t, f)
        }
    }
}
