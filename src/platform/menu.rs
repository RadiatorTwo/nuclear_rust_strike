//! The port's own menu (F10): pages of rows behind tabs, as recomp_kit's options menu,
//! drawn into the window's overlay over the game. Display (`settings.rs`), Effects (the
//! modern graphics effects), Gamepad (the pad's bindings, `gamepad.rs`). The game's own
//! settings stay in its Config menu. A pad works the menu too (`Input::Pad`).
//!
//! It lives on the window's thread (`window.rs` owns a `Menu` while it is open and hands it
//! the input; the game gets none of it, but for keys and buttons going up). Changes are used
//! at once and saved. While it is open a mission stands still (`frames.rs`: `wait_closed`).
//!
//! Keys: Up / Down choose a row, Left / Right change it, Enter / Space the next choice, Tab /
//! Page Up / Page Down the page (pad: LB / RB), F10 or Escape close it. The mouse: a click on a
//! tab turns to it; on a value's left half back, else on. A page longer than the panel scrolls,
//! in smaller text. It opens at the page shown last.

use super::font::{FIRST, GLYPHS};
use super::gamepad::{self, Control};
use super::window::Input;
use crate::settings::{self, FrameRate};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The overlay's size: stretched over the 4:3 middle of the picture.
pub const W: i32 = 640;
pub const H: i32 = 480;

/// The key that opens and closes the menu (F10).
pub const KEY: u8 = 0x79;
/// The frame rate display on or off (F12; the game does not see it).
pub const KEY_FPS: u8 = 0x7b;

static OPEN: AtomicBool = AtomicBool::new(false);
/// The page last shown: the menu opens at it again.
static LAST_PAGE: AtomicUsize = AtomicUsize::new(0);

/// Is the menu open? Any thread.
pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// The game thread, at the start of a mission frame: wait while the menu is open, drawing
/// pictures (`draw`) so that changes show. Returns how long it waited.
pub fn wait_closed(mut draw: impl FnMut()) -> Duration {
    let start = Instant::now();
    while is_open() {
        draw();
        super::without_turn(|| std::thread::sleep(Duration::from_millis(4)));
    }
    start.elapsed()
}

/// What the window has to do for a change.
pub enum Action {
    Fullscreen(bool),
    /// the window's size (None: the default, 1280x960 at the desktop's scale)
    Window(Option<(u32, u32)>),
}

const RATES: [u32; 6] = [30, 60, 75, 120, 144, 240];
/// window sizes offered (those that fit the display): 4:3, then 16:9 (widescreen)
const SIZES: [(u32, u32); 11] = [
    (960, 720),
    (1280, 960),
    (1440, 1080),
    (1600, 1200),
    (1920, 1440),
    (2880, 2160),
    (1280, 720),
    (1600, 900),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Fullscreen,
    Window,
    FrameRate,
    Vsync,
    Msaa,
    Filter,
    Wide,
    ShowFps,
    Ao,
    Lights,
    LitSmoke,
    Shadows,
    ShadowQuality,
    Bloom,
    Heat,
    Particles,
    TerrainTone,
    Depth,
    Tonemap,
    /// a lighting effect's switch and strength (`sunlight::Knob`)
    LightOn(super::sunlight::Knob),
    Light(super::sunlight::Knob),
    /// a gamepad action (`gamepad::ACTIONS`)
    Bind(usize),
    Reset,
    Close,
}

const DISPLAY: &[Row] = &[Row::Fullscreen, Row::Window, Row::FrameRate, Row::Vsync, Row::Msaa, Row::Filter, Row::Wide, Row::ShowFps, Row::Close];
const EFFECTS: &[Row] = &[Row::Depth, Row::Ao, Row::Lights, Row::LitSmoke, Row::Shadows, Row::ShadowQuality, Row::Bloom, Row::Heat, Row::Particles, Row::TerrainTone, Row::Close];
#[allow(dead_code)]
const LIGHTING: &[Row] = {
    use super::sunlight::Knob;
    &[
        Row::Tonemap,
        Row::LightOn(Knob::Sun),
        Row::Light(Knob::Sun),
        Row::LightOn(Knob::Tint),
        Row::Light(Knob::Tint),
        Row::Close,
    ]
};
const PAD: &[Row] = &{
    let mut r = [Row::Close; gamepad::ACTIONS.len() + 2];
    let mut k = 0;
    while k < gamepad::ACTIONS.len() {
        r[k] = Row::Bind(k);
        k += 1;
    }
    r[k] = Row::Reset;
    r
};

/// The pages (tabs): title and rows.
/// The Lighting page (`LIGHTING`) is left out for now (2026-12-13): its effects are off
/// (`sunlight::init`, `tonemap::init`).
const PAGES: [(&str, &[Row]); 3] = [("Display", DISPLAY), ("Effects", EFFECTS), ("Gamepad", PAD)];

pub struct Menu {
    /// the page shown (`PAGES`)
    page: usize,
    sel: usize,
    /// the first row shown (a long page scrolls)
    top: usize,
    /// the row under the mouse
    hot: Option<usize>,
    /// the mouse in overlay pixels (`Input::Move` comes converted)
    mouse: (i32, i32),
    /// the display's size (window sizes larger are not offered)
    display: (u32, u32),
    /// the window is fullscreen (Alt+Enter changes it too)
    pub fullscreen: bool,
    /// the gamepad action waiting for a control to be pressed
    capture: Option<usize>,
}

impl Menu {
    pub fn open(display: (u32, u32), fullscreen: bool) -> Menu {
        OPEN.store(true, Ordering::Relaxed);
        let page = LAST_PAGE.load(Ordering::Relaxed) % PAGES.len();
        Menu { page, sel: 0, top: 0, hot: None, mouse: (-1, -1), display, fullscreen, capture: None }
    }

    fn rows(&self) -> &'static [Row] {
        PAGES[self.page].1
    }

    /// The window sizes offered (None: the default), with the one in effect.
    fn sizes(&self, cur: Option<(u32, u32)>) -> Vec<Option<(u32, u32)>> {
        let mut v = vec![None];
        v.extend(SIZES.iter().filter(|&&(w, h)| w <= self.display.0 && h <= self.display.1).map(|&z| Some(z)));
        if !v.contains(&cur) {
            v.push(cur);
        }
        v
    }

    /// The choices of a row as (text, value index), and the one in effect.
    fn choices(&self, r: Row) -> (Vec<String>, usize) {
        let s = settings::get();
        match r {
            Row::Fullscreen => (vec!["Off".into(), "On".into()], self.fullscreen as usize),
            Row::Window => {
                let v = self.sizes(s.window);
                let k = v.iter().position(|&z| z == s.window).unwrap();
                (v.iter().map(|z| z.map_or("Auto".into(), |(w, h)| format!("{w}x{h}"))).collect(), k)
            }
            Row::FrameRate => {
                let v = rates(s.frame_rate);
                let k = v.iter().position(|&r| r == s.frame_rate).unwrap();
                (v.iter().map(|&r| rate_text(r)).collect(), k)
            }
            Row::Vsync => (vec!["Off".into(), "On".into()], s.vsync as usize),
            Row::Msaa => {
                let c = settings::MSAA_CHOICES;
                (c.iter().map(|&n| if n == 0 { "Off".into() } else { format!("{n}x") }).collect(), c.iter().position(|&n| n == s.msaa).unwrap_or(0))
            }
            Row::Filter => {
                let c = settings::FILTER_CHOICES;
                let text = |n: u32| match n {
                    0 => "Original".to_string(),
                    1 => "Trilinear".into(),
                    n => format!("Anisotropic {n}x"),
                };
                (c.iter().map(|&n| text(n)).collect(), c.iter().position(|&n| n == s.texture_filter).unwrap_or(0))
            }
            Row::Wide => (vec!["Off".into(), "On".into()], s.widescreen as usize),
            Row::ShowFps => (vec!["Off".into(), "On".into()], super::stats::on() as usize),
            Row::Ao => (vec!["Off".into(), "On".into()], s.ambient_occlusion as usize),
            Row::Lights => (vec!["Off".into(), "On".into()], s.dynamic_lights as usize),
            Row::LitSmoke => (vec!["Off".into(), "On".into()], s.lit_smoke as usize),
            Row::Shadows => (vec!["Off".into(), "On".into()], s.shadows as usize),
            Row::ShadowQuality => {
                let all = settings::ShadowQuality::ALL;
                (vec!["Low".into(), "Mid".into(), "High".into(), "Ultra".into()], all.iter().position(|&q| q == s.shadow_quality).unwrap_or(1))
            }
            Row::Bloom => (vec!["Off".into(), "On".into()], s.bloom as usize),
            Row::Heat => (vec!["Off".into(), "On".into()], s.heat_shimmer as usize),
            Row::Particles => (vec!["Off".into(), "On".into()], s.particles as usize),
            Row::TerrainTone => (vec!["Off".into(), "On".into()], s.terrain_tone as usize),
            Row::Depth => (vec!["Off".into(), "On".into()], s.depth_buffer as usize),
            Row::Tonemap => {
                let all = settings::Tonemap::ALL;
                (vec!["Off".into(), "Soft".into(), "AgX".into(), "ACES".into()], all.iter().position(|&t| t == s.tonemap).unwrap_or(0))
            }
            Row::LightOn(k) => (vec!["Off".into(), "On".into()], k.on() as usize),
            Row::Light(k) => {
                let c = k.choices();
                let text = |n: u32| if n == 0 { "Off".to_string() } else { format!("{n}%") };
                (c.iter().map(|&n| text(n)).collect(), c.iter().position(|&n| n == k.get()).unwrap_or(0))
            }
            Row::Bind(_) | Row::Reset | Row::Close => (Vec::new(), 0),
        }
    }

    /// Move a row's choice by `d` (wrapping) and use it.
    fn change(&mut self, r: Row, d: i32) -> Option<Action> {
        let (c, k) = self.choices(r);
        if c.is_empty() {
            return None;
        }
        let k = (k as i32 + d).rem_euclid(c.len() as i32) as usize;
        let s = settings::get();
        match r {
            Row::Fullscreen => {
                self.fullscreen = k == 1;
                return Some(Action::Fullscreen(self.fullscreen));
            }
            Row::Window => {
                let z = self.sizes(s.window)[k];
                settings::update(|s| s.window = z);
                return Some(Action::Window(z));
            }
            Row::FrameRate => super::frames::set_rate(rates(s.frame_rate)[k]),
            Row::Vsync => super::frames::set_vsync(k == 1),
            Row::Msaa => super::glide::set_msaa(settings::MSAA_CHOICES[k]),
            Row::Filter => super::glide::set_filtering(settings::FILTER_CHOICES[k]),
            Row::Wide => settings::update(|s| s.widescreen = k == 1),
            Row::ShowFps => super::stats::set(k == 1),
            Row::Ao => super::ao::set_enabled(k == 1),
            Row::Lights => super::lights::set_enabled(k == 1),
            Row::LitSmoke => super::lights::set_smoke(k == 1),
            Row::Shadows => super::shadows::set_enabled(k == 1),
            Row::ShadowQuality => super::shadows::set_quality(settings::ShadowQuality::ALL[k]),
            Row::Bloom => super::bloom::set_enabled(k == 1),
            Row::Heat => super::heat::set_enabled(k == 1),
            Row::Particles => super::particles::set_enabled(k == 1),
            Row::TerrainTone => super::tone::set_enabled(k == 1),
            Row::Depth => super::zbuffer::set_enabled(k == 1),
            Row::Tonemap => super::tonemap::set_curve(settings::Tonemap::ALL[k]),
            Row::LightOn(l) => l.set_on(k == 1),
            Row::Light(l) => l.set(l.choices()[k]),
            Row::Bind(_) | Row::Reset | Row::Close => {}
        }
        None
    }

    /// Enter (or a click, or A) on a row: Close closes, Reset the pad's defaults, a binding row
    /// waits for a pad control, the others go to the next choice (`d`: a click's direction).
    fn enter(&mut self, k: usize, d: i32, out: &mut Vec<Action>) -> Result<(), ()> {
        self.sel = k;
        match self.rows()[k] {
            Row::Close => return self.close(),
            Row::Reset => gamepad::reset(),
            Row::Bind(a) => self.capture = Some(a),
            r => out.extend(self.change(r, d)),
        }
        Ok(())
    }

    /// Choose row `k` and scroll it into view.
    fn select(&mut self, k: usize) {
        self.sel = k;
        let shown = self.shown();
        if k < self.top {
            self.top = k;
        } else if k >= self.top + shown {
            self.top = k + 1 - shown;
        }
    }

    fn up(&mut self) {
        let n = self.rows().len();
        self.select((self.sel + n - 1) % n);
    }

    fn down(&mut self) {
        self.select((self.sel + 1) % self.rows().len());
    }

    /// Turn `d` pages on (wrapping).
    fn turn(&mut self, d: i32) {
        self.page = (self.page as i32 + d).rem_euclid(PAGES.len() as i32) as usize;
        LAST_PAGE.store(self.page, Ordering::Relaxed);
        self.sel = 0;
        self.top = 0;
        self.hot = None;
        self.capture = None;
    }

    /// A pad control while open: bound while a binding waits for one, else the arrows, Enter,
    /// Escape, (X) unbinding and LB / RB the page.
    fn pad(&mut self, c: Control, out: &mut Vec<Action>) -> Result<(), ()> {
        if let Some(a) = self.capture.take() {
            gamepad::toggle(a, c);
            return Ok(());
        }
        let sel = self.rows()[self.sel];
        match c {
            Control::DUp | Control::LUp => self.up(),
            Control::DDown | Control::LDown => self.down(),
            Control::DLeft | Control::LLeft => out.extend(self.change(sel, -1)),
            Control::DRight | Control::LRight => out.extend(self.change(sel, 1)),
            Control::LB => self.turn(-1),
            Control::RB => self.turn(1),
            Control::A => return self.enter(self.sel, 1, out),
            Control::B | Control::Start => return self.close(),
            Control::X => self.unbind(),
            _ => {}
        }
        Ok(())
    }

    fn unbind(&mut self) {
        if let Row::Bind(a) = self.rows()[self.sel] {
            gamepad::clear(a);
        }
    }

    /// Input while open (a move in overlay pixels): `Err(())` closes the menu. The actions are
    /// the window's to do.
    pub fn input(&mut self, i: &Input, out: &mut Vec<Action>) -> Result<(), ()> {
        if let Input::Pad(c) = *i {
            return self.pad(c, out);
        }
        // a binding waiting for a pad control: a key or a click gives up
        if self.capture.is_some() {
            if let Input::Key { down: true, .. } | Input::Button(_, true) = i {
                self.capture = None;
            }
            return Ok(());
        }
        let sel = self.rows()[self.sel];
        match *i {
            Input::Key { vk, down: true, .. } => match vk {
                KEY | 0x1b => return self.close(),
                0x26 => self.up(),
                0x28 => self.down(),
                0x25 => out.extend(self.change(sel, -1)),
                0x27 => out.extend(self.change(sel, 1)),
                // Page Up; Page Down, Tab
                0x21 => self.turn(-1),
                0x22 | 0x09 => self.turn(1),
                0x0d | 0x20 => return self.enter(self.sel, 1, out),
                // Delete, Backspace
                0x2e | 0x08 => self.unbind(),
                _ => {}
            },
            Input::Move(x, y) => {
                self.mouse = (x, y);
                self.hot = self.row_at(x, y).map(|(k, _)| k);
            }
            Input::Button(0, true) => {
                let (x, y) = self.mouse;
                if let Some(p) = self.tab_at(x, y) {
                    self.turn(p as i32 - self.page as i32);
                } else if let Some((k, left)) = self.row_at(x, y) {
                    return self.enter(k, if left { -1 } else { 1 }, out);
                }
            }
            // the wheel scrolls a long page, else changes the row's value
            Input::Wheel(w) if self.shown() < self.rows().len() => {
                let most = self.rows().len() - self.shown();
                self.top = (self.top as i32 - w.signum()).clamp(0, most as i32) as usize;
            }
            Input::Wheel(w) => out.extend(self.change(sel, w.signum())),
            _ => {}
        }
        Ok(())
    }

    fn close(&mut self) -> Result<(), ()> {
        OPEN.store(false, Ordering::Relaxed);
        Err(())
    }

    /// The menu as ARGB pixels, W x H.
    pub fn render(&self) -> Vec<u32> {
        let mut cv = Canvas { px: vec![DIM; (W * H) as usize] };
        let p = self.panel();
        cv.fill(p, PANEL);
        cv.frame(p, EDGE_HI);
        cv.frame(inset(p, 1), EDGE);
        for (k, (title, _)) in PAGES.iter().enumerate() {
            let t = self.tab(k);
            let on = k == self.page;
            cv.fill(t, if on { FACE_HOT } else { CAPTION });
            if on {
                cv.frame(t, EDGE_HI);
            }
            cv.label(t, title, if on { TEXT } else { TEXT_OFF }, 1, 2);
        }
        let rows = self.rows();
        let scale = self.scale();
        for (k, &r) in rows.iter().enumerate() {
            let Some(rr) = self.row_rect(k) else { continue };
            let sel = k == self.sel;
            if sel || self.hot == Some(k) {
                cv.fill(rr, if sel { FACE_HOT } else { FACE });
            }
            if sel {
                cv.frame(rr, EDGE_HI);
            }
            match r {
                Row::Close => {
                    cv.label(rr, "Close", TEXT, 1, scale);
                    continue;
                }
                Row::Reset => {
                    cv.label(rr, "Default bindings", TEXT, 1, scale);
                    continue;
                }
                Row::Bind(a) => {
                    cv.label([rr[0] + 12, rr[1], rr[2], rr[3]], gamepad::ACTIONS[a].label, TEXT, 0, scale);
                    let waiting = self.capture == Some(a);
                    let text = if waiting {
                        "Press a control...".to_string()
                    } else {
                        let c: Vec<&str> = gamepad::binding(a).iter().map(|c| c.name()).collect();
                        if c.is_empty() { "-".to_string() } else { c.join(", ") }
                    };
                    cv.label([rr[0] + 200, rr[1], rr[2] - 10, rr[3]], &text, if waiting { MARK } else { TEXT }, 0, scale);
                    continue;
                }
                _ => {}
            }
            let name = match r {
                Row::Fullscreen => "Fullscreen",
                Row::Window => "Window size",
                Row::FrameRate => "Frame rate",
                Row::Vsync => "Vsync",
                Row::Msaa => "Anti-aliasing",
                Row::Filter => "Textures",
                Row::Wide => "Widescreen",
                Row::ShowFps => "Frame rate display",
                Row::Ao => "Ambient occlusion",
                Row::Lights => "Dynamic lights",
                Row::LitSmoke => "Lit smoke",
                Row::Shadows => "Shadows",
                Row::ShadowQuality => "Shadow quality",
                Row::Bloom => "Bloom",
                Row::Heat => "Heat shimmer",
                Row::Particles => "Particles",
                Row::TerrainTone => "Terrain tone",
                Row::Depth => "Depth buffer",
                Row::Tonemap => "Tone mapping (HDR)",
                Row::Light(_) => "   Strength",
                Row::LightOn(k) => match k {
                    super::sunlight::Knob::Sun => "Sunlight",
                    super::sunlight::Knob::Tint => "Sun and shade colour",
                },
                Row::Bind(_) | Row::Reset | Row::Close => unreachable!(),
            };
            cv.label([rr[0] + 12, rr[1], rr[2], rr[3]], name, TEXT, 0, scale);
            let (c, i) = self.choices(r);
            let v = value_rect(rr);
            cv.label(v, "<", MARK, 0, scale);
            cv.label(v, ">", MARK, 2, scale);
            cv.label(v, &c[i], TEXT, 1, scale);
        }
        // more rows above or below
        if self.top > 0 {
            cv.label(self.list_edge(false), "^", MARK, 1, 1);
        }
        if self.top + self.shown() < rows.len() {
            cv.label(self.list_edge(true), "v", MARK, 1, 1);
        }
        let note = match rows[self.sel] {
            Row::Window => "Used when not fullscreen",
            Row::FrameRate => "Pictures a second; missions run 60 a second",
            Row::Vsync => "Picture changes at the display's refresh: no tearing",
            Row::Filter => "Filtering of textures the game filters",
            Row::Wide => "Missions as wide as the window, HUD in the middle",
            Row::ShowFps => "Frames a second and frame times in the corner (F12 too)",
            Row::Ao => "Corners and the ground under things darker",
            Row::Lights => "Muzzle flashes and explosions light what is near",
            Row::LitSmoke => "Smoke near fire takes its light (with dynamic lights)",
            Row::Shadows => "The sun casts shadows from what is on screen",
            Row::Bloom => "A soft glow around fire and explosions",
            Row::Heat => "The air wavers above fire and explosions",
            Row::Particles => "Sparks and debris fly from explosions",
            Row::TerrainTone => "Ground tiles meet in the same tone: no chequerboard",
            Row::Depth => "Fixes triangles drawn in front of nearer ones",
            Row::Light(_) => "How strong, when on",
            Row::LightOn(k) => match k {
                super::sunlight::Knob::Sun => "Sun and sky light the scene; strength: 0% unlit, 100% full",
                super::sunlight::Knob::Tint => "Warm where the sun shines, cool in the shade",
            },
            Row::Bind(_) if self.capture.is_some() => "Press a pad control to add it (again: remove); a key gives up",
            Row::Bind(_) => "Enter / A: add or remove a control   Delete / X: none",
            Row::Tonemap => match settings::get().tonemap {
                settings::Tonemap::Off => "Light above white is clipped",
                settings::Tonemap::Soft => "Unchanged up to bright, then a soft shoulder",
                settings::Tonemap::Agx => "Natural; highlights turn white gently",
                settings::Tonemap::Aces => "Film look: more contrast and colour",
            },
            Row::ShadowQuality => match settings::get().shadow_quality {
                settings::ShadowQuality::Low => "Fastest; things at the screen's edge may lose theirs",
                settings::ShadowQuality::Mid => "Everything around casts; soft edges",
                settings::ShadowQuality::High => "Sharper; edges a little soft",
                settings::ShadowQuality::Ultra => "Sharp edges; most work for the graphics card",
            },
            _ => "",
        };
        cv.label([p[0], p[3] - 46, p[2], p[3] - 30], note, TEXT_OFF, 1, 1);
        cv.label([p[0], p[3] - 26, p[2], p[3] - 8], "Arrows: choose and change   Tab, PgUp/PgDn, LB/RB: page   F10 or Esc: close", TEXT_OFF, 1, 1);
        cv.px
    }

    // Layout (overlay pixels).

    /// The panel: as tall as the longest page needs, at most `MAX_H`.
    fn panel(&self) -> [i32; 4] {
        let most = PAGES.iter().map(|p| p.1.len()).max().unwrap_or(1) as i32;
        let h = (TOP + most * ROW_H + BOTTOM).min(MAX_H);
        let (x, y) = ((W - PANEL_W) / 2, (H - h) / 2);
        [x, y, x + PANEL_W, y + h]
    }

    /// The page's rows fit at full size.
    fn roomy(&self) -> bool {
        let p = self.panel();
        TOP + self.rows().len() as i32 * ROW_H + BOTTOM <= p[3] - p[1]
    }

    fn row_h(&self) -> i32 {
        if self.roomy() { ROW_H } else { ROW_H_SMALL }
    }

    fn scale(&self) -> i32 {
        if self.roomy() { 2 } else { 1 }
    }

    /// How many rows the panel shows.
    fn shown(&self) -> usize {
        let p = self.panel();
        (((p[3] - p[1] - TOP - BOTTOM) / self.row_h()).max(1) as usize).min(self.rows().len())
    }

    /// Where the marks for more rows go: above the first row shown or below the last.
    fn list_edge(&self, below: bool) -> [i32; 4] {
        let p = self.panel();
        let y = if below { p[1] + TOP + self.shown() as i32 * self.row_h() } else { p[1] + TOP - 9 };
        [p[0], y, p[2], y + 8]
    }

    fn tab(&self, k: usize) -> [i32; 4] {
        let p = self.panel();
        let n = PAGES.len() as i32;
        let w = (p[2] - p[0] - 4) / n;
        let x = p[0] + 2 + k as i32 * w;
        [x, p[1] + 2, x + w, p[1] + 24]
    }

    /// Row `k`'s rectangle, None when it is scrolled out of view.
    fn row_rect(&self, k: usize) -> Option<[i32; 4]> {
        let at = k.checked_sub(self.top).filter(|&a| a < self.shown())?;
        let p = self.panel();
        let h = self.row_h();
        let y = p[1] + TOP + at as i32 * h;
        Some([p[0] + 10, y, p[2] - 10, y + h - 2])
    }

    fn tab_at(&self, x: i32, y: i32) -> Option<usize> {
        (0..PAGES.len()).find(|&k| inside(self.tab(k), x, y))
    }

    /// The row at (x, y), and whether it is on the left half of its value.
    fn row_at(&self, x: i32, y: i32) -> Option<(usize, bool)> {
        (0..self.rows().len()).find_map(|k| {
            let r = self.row_rect(k)?;
            let v = value_rect(r);
            inside(r, x, y).then_some((k, x < (v[0] + v[2]) / 2))
        })
    }
}

/// The frame rates offered, with the one in effect.
fn rates(cur: FrameRate) -> Vec<FrameRate> {
    let mut v = vec![FrameRate::Display];
    v.extend(RATES.iter().map(|&n| FrameRate::Fps(n)));
    v.push(FrameRate::Unlimited);
    if !v.contains(&cur) {
        v.insert(v.len() - 1, cur);
    }
    v
}

fn rate_text(r: FrameRate) -> String {
    match r {
        FrameRate::Display => "Display".into(),
        FrameRate::Unlimited => "Unlimited".into(),
        FrameRate::Fps(n) => n.to_string(),
    }
}

const PANEL_W: i32 = 560;
const ROW_H: i32 = 32;
const ROW_H_SMALL: i32 = 18;
/// the rows' start below the panel's top (under the tabs), the room under them (notes)
const TOP: i32 = 38;
const BOTTOM: i32 = 60;
/// the tallest panel
const MAX_H: i32 = 460;

fn value_rect(r: [i32; 4]) -> [i32; 4] {
    [r[0] + 270, r[1], r[2] - 10, r[3]]
}

fn inside(r: [i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

const DIM: u32 = 0x8000_0000;
const PANEL: u32 = 0xf00a_1440;
const CAPTION: u32 = 0xff1c_3c9c;
const EDGE: u32 = 0xff3c_64d2;
const EDGE_HI: u32 = 0xff6a_9cff;
const FACE: u32 = 0xff0c_1e5a;
const FACE_HOT: u32 = 0xff1a_3a9a;
const TEXT: u32 = 0xffe8_f0ff;
const TEXT_OFF: u32 = 0xff8a_9aca;
const MARK: u32 = 0xff7f_d0ff;

fn inset(r: [i32; 4], d: i32) -> [i32; 4] {
    [r[0] + d, r[1] + d, r[2] - d, r[3] - d]
}

struct Canvas {
    px: Vec<u32>,
}

impl Canvas {
    fn put(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && x < W && y >= 0 && y < H {
            let p = &mut self.px[(y * W + x) as usize];
            *p = over(*p, c);
        }
    }

    fn fill(&mut self, r: [i32; 4], c: u32) {
        for y in r[1]..r[3] {
            for x in r[0]..r[2] {
                self.put(x, y, c);
            }
        }
    }

    fn frame(&mut self, r: [i32; 4], c: u32) {
        self.fill([r[0], r[1], r[2], r[1] + 1], c);
        self.fill([r[0], r[3] - 1, r[2], r[3]], c);
        self.fill([r[0], r[1] + 1, r[0] + 1, r[3] - 1], c);
        self.fill([r[2] - 1, r[1] + 1, r[2], r[3] - 1], c);
    }

    /// Text at `scale` with its top left at (x, y).
    fn text(&mut self, x: i32, y: i32, s: &str, c: u32, scale: i32) {
        let mut x = x;
        for ch in s.chars() {
            let Some((g, l, w)) = glyph(ch) else {
                x += 3 * scale;
                continue;
            };
            for (row, bits) in g.iter().enumerate() {
                for col in l..l + w {
                    if bits >> col & 1 != 0 {
                        let (px, py) = (x + (col - l) * scale, y + row as i32 * scale);
                        self.fill([px, py, px + scale, py + scale], c);
                    }
                }
            }
            x += (w + 1) * scale;
        }
    }

    /// Text in a rectangle: `align` 0 left, 1 centred, 2 right; vertically centred.
    fn label(&mut self, r: [i32; 4], s: &str, c: u32, align: u8, scale: i32) {
        let w = text_width(s) * scale;
        let x = match align {
            1 => (r[0] + r[2] - w) / 2,
            2 => r[2] - w,
            _ => r[0],
        };
        self.text(x, (r[1] + r[3] - 8 * scale) / 2 + scale, s, c, scale);
    }
}

/// `c` (ARGB) over `p` (ARGB).
fn over(p: u32, c: u32) -> u32 {
    let a = c >> 24;
    if a == 255 || p >> 24 == 0 {
        return c;
    }
    let mix = |sh: u32| (((c >> sh) & 0xff) * a + ((p >> sh) & 0xff) * (255 - a)) / 255 << sh;
    (a.max(p >> 24) << 24) | mix(16) | mix(8) | mix(0)
}

/// A character's glyph, its first column and width (None: blank, e.g. a space).
pub(super) fn glyph(ch: char) -> Option<(&'static [u8; 8], i32, i32)> {
    let ch = if ch.is_ascii() { ch } else { '?' };
    let g = GLYPHS.get((ch as u8).checked_sub(FIRST)? as usize)?;
    let cols = g.iter().fold(0u8, |a, &b| a | b);
    if cols == 0 {
        return None;
    }
    let l = cols.trailing_zeros() as i32;
    let r = 7 - cols.leading_zeros() as i32;
    Some((g, l, r - l + 1))
}

fn text_width(s: &str) -> i32 {
    let w: i32 = s.chars().map(|ch| glyph(ch).map_or(3, |g| g.2 + 1)).sum();
    (w - 1).max(0)
}
