//! Tone mapping (as future_rust_cop's): the game's target is floating point (RGBA16F), so the
//! light pass (`sunlight.rs`), the dynamic lights, additive effects and the bloom may go above
//! 1.0. The last pass of `glide`'s `post_3d` brings the 3D picture back into 0..1 by a curve,
//! before the HUD is drawn (the HUD stays unmapped). The output is an ordinary 8-bit picture.
//!
//! Setting `tonemap` (F10 Lighting page, `NSTRIKE_TONEMAP=off|soft|agx|aces`): Off clips at 1.0
//! (as before), Soft is unchanged up to `KNEE` with a soft shoulder above, AgX and ACES take the
//! values as display values (linear by a gamma of 2.2) and give display values back.
//! `NSTRIKE_EXPOSURE` scales the light before AgX and ACES (1.0).

use crate::settings::Tonemap;
use glow::HasContext;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// `Tonemap::ALL`'s index.
static CURVE: AtomicU8 = AtomicU8::new(0);

/// At start: the setting. Left out of the menus with the lighting for now (2026-12-13): Off
/// unless `NSTRIKE_TONEMAP` names a curve (the file's is not read).
pub fn init() {
    let t = if std::env::var_os("NSTRIKE_TONEMAP").is_some() { crate::settings::get().tonemap } else { Tonemap::Off };
    CURVE.store(Tonemap::ALL.iter().position(|&c| c == t).unwrap_or(0) as u8, Relaxed);
}

pub fn curve() -> Tonemap {
    Tonemap::ALL[CURVE.load(Relaxed) as usize % Tonemap::ALL.len()]
}

/// Changed in our menu: saved, and used from the next picture on.
pub fn set_curve(t: Tonemap) {
    crate::settings::update(|s| s.tonemap = t);
    CURVE.store(Tonemap::ALL.iter().position(|&c| c == t).unwrap_or(0) as u8, Relaxed);
}

/// Soft: unchanged up to here.
const KNEE: f32 = 0.7;

const FS: &str = r#"
uniform sampler2D picture;
uniform int curve;
uniform float knee;
uniform float exposure;
out vec4 o;

vec3 soft(vec3 c) {
    // on the largest channel, the others scaled with it: the hue is kept
    float m = max(max(c.r, c.g), c.b);
    if (m <= knee) return c;
    float s = knee + (1.0 - knee) * (1.0 - exp(-(m - knee) / (1.0 - knee)));
    return c * (s / m);
}

// AgX's base transform (no look): inset, log2 encoding, sigmoid, outset
vec3 agx(vec3 c) {
    const mat3 inset = mat3(0.842479062253094, 0.0423282422610123, 0.0423756549057051,
                            0.0784335999999992, 0.878468636469772, 0.0784336,
                            0.0792237451477643, 0.0791661274605434, 0.879142973793104);
    const mat3 outset = mat3(1.19687900512017, -0.0528968517574562, -0.0529716355144438,
                             -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
                             -0.0990297440797205, -0.0989611768448433, 1.15107367264116);
    const float lo = -12.47393;
    const float hi = 4.026069;
    vec3 x = inset * (pow(max(c, 0.0), vec3(2.2)) * exposure);
    x = (clamp(log2(max(x, 1e-10)), lo, hi) - lo) / (hi - lo);
    vec3 x2 = x * x;
    vec3 x4 = x2 * x2;
    x = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
    return clamp(outset * x, 0.0, 1.0);
}

// ACES, Narkowicz's fit; exposure 0.8 (his 0.6 left the game's white at 0.84)
vec3 aces(vec3 c) {
    vec3 x = pow(max(c, 0.0), vec3(2.2)) * 0.8 * exposure;
    x = clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
    return pow(x, vec3(1.0 / 2.2));
}

void main() {
    vec4 c = texelFetch(picture, ivec2(gl_FragCoord.xy), 0);
    vec3 r = curve == 1 ? soft(c.rgb) : curve == 2 ? agx(c.rgb) : aces(c.rgb);
    o = vec4(r, 1.0);
}
"#;

/// The pass's program and its copy of the picture.
pub struct Pass {
    prog: glow::Program,
    vao: glow::VertexArray,
    copy: Option<((u32, u32), glow::Texture, glow::Framebuffer)>,
}

impl Pass {
    pub fn new(gl: &glow::Context) -> Pass {
        let vao = unsafe { gl.create_vertex_array().expect("GL vertex array") };
        Pass { prog: super::gl::compile(gl, super::ao::VS, FS), vao, copy: None }
    }

    fn drop_copy(&mut self, gl: &glow::Context) {
        if let Some((_, t, f)) = self.copy.take() {
            unsafe {
                gl.delete_framebuffer(f);
                gl.delete_texture(t);
            }
        }
    }

    pub fn delete(&mut self, gl: &glow::Context) {
        self.drop_copy(gl);
        unsafe {
            super::gl::delete_program(gl, self.prog);
            gl.delete_vertex_array(self.vao);
        }
    }

    /// The picture in `out` (`target` its size) through `curve`: copied (resolved when
    /// multisampled), then drawn back mapped.
    pub fn run(&mut self, gl: &glow::Context, target: (u32, u32), out: glow::Framebuffer, curve: Tonemap) {
        if self.copy.as_ref().is_none_or(|c| c.0 != target) {
            self.drop_copy(gl);
            unsafe {
                let t = super::gl::texture(gl, false);
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA16F as i32, target.0 as i32, target.1 as i32, 0, glow::RGBA, glow::HALF_FLOAT, glow::PixelUnpackData::Slice(None));
                let f = gl.create_framebuffer().expect("GL framebuffer");
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
                self.copy = Some((target, t, f));
            }
        }
        let Some((_, copy, copy_fbo)) = self.copy else { return };
        let (w, h) = (target.0 as i32, target.1 as i32);
        let u = |n: &'static str| super::gl::uniform(gl, self.prog, n);
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(copy_fbo));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(out));
            gl.viewport(0, 0, w, h);
            gl.use_program(Some(self.prog));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(copy));
            gl.uniform_1_i32(u("picture").as_ref(), 0);
            gl.uniform_1_i32(u("curve").as_ref(), curve as i32);
            gl.uniform_1_f32(u("knee").as_ref(), KNEE);
            gl.uniform_1_f32(u("exposure").as_ref(), super::ao::tune("NSTRIKE_EXPOSURE", 1.0));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }
}
