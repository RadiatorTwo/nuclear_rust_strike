//! The launcher's look, after Nuclear Strike's front end: black, every box a thin double frame
//! in phosphor green joined by green lines, a radar scope in the top left corner, the menu's
//! items in white bold lettering (the one chosen boxed in white), the main button red, values
//! in the tactical map's yellow. Drawn here, no picture or font of the game is used; the bold
//! face is Windows' Arial Bold when there is one.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Response, Sense,
    Shadow, Stroke, StrokeKind, TextStyle, Ui, Vec2, pos2, vec2,
};

pub const BLACK: Color32 = Color32::from_rgb(0, 0, 0);
pub const GREEN: Color32 = Color32::from_rgb(46, 230, 70);
pub const GREEN_DIM: Color32 = Color32::from_rgb(24, 130, 40);
pub const GREEN_DARK: Color32 = Color32::from_rgb(0, 46, 10);
pub const WHITE: Color32 = Color32::from_rgb(238, 242, 238);
pub const YELLOW: Color32 = Color32::from_rgb(232, 222, 40);
pub const RED: Color32 = Color32::from_rgb(196, 18, 18);
pub const TEXT_DIM: Color32 = Color32::from_rgb(122, 176, 128);

/// The bold face (menu items, titles, buttons).
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let windows = std::env::var_os("WINDIR").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), Into::into);
    let display_fonts = match std::fs::read(windows.join(r"Fonts\arialbd.ttf")) {
        Ok(bytes) => {
            fonts.font_data.insert("bold".into(), FontData::from_owned(bytes).into());
            let mut v = vec!["bold".to_string()];
            v.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
            v
        }
        Err(_) => fonts.families[&FontFamily::Proportional].clone(),
    };
    fonts.families.insert(FontFamily::Name("display".into()), display_fonts);
    ctx.set_fonts(fonts);

    let mut style = (*ctx.global_style()).clone();
    style.text_styles = [
        (TextStyle::Heading, display(20.0)),
        (TextStyle::Body, FontId::proportional(15.0)),
        (TextStyle::Button, display(14.0)),
        (TextStyle::Small, FontId::proportional(12.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();
    style.spacing.item_spacing = vec2(10.0, 9.0);
    style.spacing.button_padding = vec2(12.0, 5.0);
    style.spacing.interact_size = vec2(40.0, 26.0);
    style.spacing.icon_width = 18.0;
    style.spacing.icon_width_inner = 10.0;
    style.spacing.combo_width = 220.0;

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.override_text_color = Some(WHITE);
    v.panel_fill = BLACK;
    v.window_fill = Color32::from_rgb(0, 10, 2);
    v.window_stroke = Stroke::new(1.5, GREEN);
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.popup_shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_rgba_unmultiplied(0, 255, 60, 18) };
    v.extreme_bg_color = Color32::from_rgb(0, 18, 4);
    v.selection.bg_fill = Color32::from_rgb(0, 96, 22);
    v.selection.stroke = Stroke::new(1.0, WHITE);
    v.hyperlink_color = GREEN;
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, GREEN_DIM);
    w.noninteractive.fg_stroke = Stroke::new(1.0, WHITE);
    w.inactive.bg_fill = Color32::from_rgb(0, 20, 5);
    w.inactive.weak_bg_fill = Color32::from_rgb(0, 20, 5);
    w.inactive.bg_stroke = Stroke::new(1.0, GREEN_DIM);
    w.inactive.fg_stroke = Stroke::new(1.5, WHITE);
    w.hovered.bg_fill = GREEN_DARK;
    w.hovered.weak_bg_fill = GREEN_DARK;
    w.hovered.bg_stroke = Stroke::new(1.5, GREEN);
    w.hovered.fg_stroke = Stroke::new(1.5, WHITE);
    w.hovered.expansion = 0.0;
    w.active.bg_fill = Color32::from_rgb(0, 80, 18);
    w.active.weak_bg_fill = Color32::from_rgb(0, 80, 18);
    w.active.bg_stroke = Stroke::new(1.5, GREEN);
    w.active.fg_stroke = Stroke::new(1.5, WHITE);
    w.active.expansion = 0.0;
    for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active] {
        s.corner_radius = CornerRadius::ZERO;
    }
    w.open = w.hovered;
    ctx.set_global_style(style);
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// The window's background: black, a faint grid as the tactical map's.
pub fn background(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, 0, BLACK);
    let grid = Stroke::new(1.0, Color32::from_rgba_unmultiplied(30, 120, 40, 10));
    let mut x = rect.left() + 24.0;
    while x < rect.right() {
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], grid);
        x += 24.0;
    }
    let mut y = rect.top() + 24.0;
    while y < rect.bottom() {
        painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], grid);
        y += 24.0;
    }
}

/// A box of the front end: black inside, two thin green frames 3 pixels apart.
pub fn frame(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, 0, BLACK);
    painter.rect_stroke(rect, 0, Stroke::new(1.5, GREEN), StrokeKind::Inside);
    painter.rect_stroke(rect.shrink(3.5), 0, Stroke::new(1.0, GREEN_DIM), StrokeKind::Inside);
}

/// A line joining two boxes: two green lines side by side.
pub fn link(painter: &Painter, a: Pos2, b: Pos2) {
    let d = b - a;
    let n = vec2(-d.y, d.x).normalized() * 1.5;
    painter.line_segment([a + n, b + n], Stroke::new(1.0, GREEN));
    painter.line_segment([a - n, b - n], Stroke::new(1.0, GREEN_DIM));
}

/// The radar scope at `t` seconds: a green disc with rings and a cross, the sweep turning once
/// in 4 s with its fading trail, blips lighting up as it passes.
pub fn radar(painter: &Painter, rect: Rect, t: f64) {
    frame(painter, rect);
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5 - 12.0;
    painter.circle_filled(c, r + 3.0, Color32::from_rgb(10, 40, 14));
    painter.circle_filled(c, r, Color32::from_rgb(8, 92, 20));
    painter.circle_stroke(c, r + 3.0, Stroke::new(1.5, GREEN));
    let line = Stroke::new(1.0, Color32::from_rgb(10, 36, 12));
    for k in [0.33, 0.66] {
        painter.circle_stroke(c, r * k, line);
    }
    painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], line);
    painter.line_segment([c - vec2(0.0, r), c + vec2(0.0, r)], line);
    for i in 0..36 {
        let a = i as f32 * std::f32::consts::TAU / 36.0;
        let dir = vec2(a.cos(), a.sin());
        let len = if i % 9 == 0 { 7.0 } else { 3.5 };
        painter.line_segment([c + dir * (r - len), c + dir * r], line);
    }
    let sweep = (t * std::f64::consts::TAU / 4.0) as f32;
    // the trail: a fan of thin triangles fading behind the beam
    let mut mesh = Mesh::default();
    let steps = 28;
    mesh.colored_vertex(c, alpha(WHITE, 120));
    for i in 0..=steps {
        let a = sweep - i as f32 * 0.035;
        let fade = (1.0 - i as f32 / steps as f32).powi(2);
        mesh.colored_vertex(c + vec2(a.cos(), a.sin()) * r, alpha(Color32::from_rgb(190, 255, 190), (fade * 130.0) as u8));
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    painter.add(mesh);
    painter.line_segment([c, c + vec2(sweep.cos(), sweep.sin()) * r], Stroke::new(1.5, WHITE));
    for (angle, dist) in [(0.9f32, 0.55f32), (2.6, 0.78), (4.1, 0.35), (5.3, 0.7)] {
        let behind = (sweep - angle).rem_euclid(std::f32::consts::TAU);
        let glow = (1.0 - behind / 3.0).max(0.0);
        if glow > 0.0 {
            let at = c + vec2(angle.cos(), angle.sin()) * r * dist;
            painter.circle_filled(at, 3.0, alpha(YELLOW, (glow * 255.0) as u8));
        }
    }
}

/// An item of the menu box: white bold lettering, boxed in white when `on` (the page shown),
/// a dark green ground when pointed at.
pub fn menu_item(ui: &mut Ui, text: &str, size: Vec2, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(rect.shrink(1.0), 0, GREEN_DARK);
    }
    if on {
        p.rect_stroke(rect.shrink(1.0), 0, Stroke::new(1.5, WHITE), StrokeKind::Inside);
    }
    let font = display(size.y * 0.52);
    p.text(rect.center() + vec2(1.5, 1.5), egui::Align2::CENTER_CENTER, text, font.clone(), Color32::from_black_alpha(220));
    p.text(rect.center(), egui::Align2::CENTER_CENTER, text, font, if on || response.hovered() { WHITE } else { Color32::from_rgb(205, 212, 205) });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The red button (the front end's Help; here Play), in a green frame.
pub fn red_button(ui: &mut Ui, text: &str, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let enabled = ui.is_enabled();
    frame(p, rect);
    let body = rect.shrink(6.0);
    let fill = match (enabled, response.is_pointer_button_down_on(), response.hovered()) {
        (false, ..) => Color32::from_rgb(70, 16, 16),
        (_, true, _) => Color32::from_rgb(150, 10, 10),
        (_, _, true) => Color32::from_rgb(232, 34, 30),
        _ => RED,
    };
    p.rect_filled(body, 0, fill);
    // lit upper and left edges, dark lower and right ones
    let lit = Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 190, 180, if enabled { 150 } else { 40 }));
    let dark = Stroke::new(1.5, Color32::from_rgba_unmultiplied(40, 0, 0, 200));
    p.line_segment([body.left_bottom(), body.left_top()], lit);
    p.line_segment([body.left_top(), body.right_top()], lit);
    p.line_segment([body.right_top(), body.right_bottom()], dark);
    p.line_segment([body.right_bottom(), body.left_bottom()], dark);
    let font = display(body.height() * 0.5);
    let color = if enabled { WHITE } else { Color32::from_gray(140) };
    p.text(body.center() + vec2(1.5, 1.5), egui::Align2::CENTER_CENTER, text, font.clone(), Color32::from_black_alpha(200));
    p.text(body.center(), egui::Align2::CENTER_CENTER, text, font, color);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// A button inside a page: a small box of the front end, as wide as its text.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    let font = display(13.0);
    let width = ui.painter().layout_no_wrap(text.to_string(), font.clone(), WHITE).size().x + 32.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let p = ui.painter();
    let enabled = ui.is_enabled();
    frame(p, rect);
    if enabled && response.hovered() {
        p.rect_filled(rect.shrink(5.0), 0, if response.is_pointer_button_down_on() { Color32::from_rgb(0, 80, 18) } else { GREEN_DARK });
    }
    p.text(rect.center(), egui::Align2::CENTER_CENTER, text, font, if enabled { WHITE } else { Color32::from_gray(110) });
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// A section's title: green bold lettering, a green line under it fading out to the right.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), display(14.0), GREEN);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y + 7.0), Sense::hover());
    ui.painter().galley(rect.left_top(), galley, GREEN);
    let bar = Rect::from_min_size(pos2(rect.left(), rect.bottom() - 2.0), vec2(rect.width(), 1.5));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(bar.left_top(), GREEN);
    mesh.colored_vertex(bar.right_top(), alpha(GREEN, 0));
    mesh.colored_vertex(bar.left_bottom(), GREEN);
    mesh.colored_vertex(bar.right_bottom(), alpha(GREEN, 0));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    ui.painter().add(mesh);
}

/// An explanation in dimmer green.
pub fn note(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(TEXT_DIM));
}
