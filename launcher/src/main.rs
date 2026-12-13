//! nstrike's launcher (egui): installs the game from the player's CD image, edits the port's
//! settings (`game_files/nstrike.toml`, the same as the F10 menu in the game), backs up the
//! saves and starts the game. It sits beside nstrike.exe and finds `game_files` as the game
//! does: the game's own `setup.rs`, `settings.rs`, `iso.rs` and `esa.rs` are compiled in.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[allow(dead_code)]
#[path = "../../src/esa.rs"]
mod esa;
mod files;
#[allow(dead_code)]
#[path = "../../src/iso.rs"]
mod iso;
#[allow(dead_code)]
#[path = "../../src/settings.rs"]
mod settings;
#[allow(dead_code)]
#[path = "../../src/setup.rs"]
mod setup;
mod theme;

use eframe::egui::{self, Color32, ComboBox, Rect, RichText, Sense, pos2, vec2};
use settings::{FILTER_CHOICES, FrameRate, MSAA_CHOICES, Settings, ShadowQuality};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use theme::{button, note, section};

const TABS: [&str; 4] = ["Game", "Display", "Effects", "Saves"];
const GAME: &str = if cfg!(windows) { "nstrike.exe" } else { "nstrike" };
/// The F10 menu's choices (`src/platform/menu.rs`).
const RATES: [u32; 6] = [30, 60, 75, 120, 144, 240];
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

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("Nuclear Strike - Launcher v", env!("CARGO_PKG_VERSION")))
            .with_inner_size([900.0, 620.0])
            .with_min_inner_size([820.0, 580.0]),
        ..Default::default()
    };
    eframe::run_native(
        "nstrike-launcher",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(App::new(&cc.egui_ctx)))
        }),
    )
}

/// The launcher's folder: its settings, backups and the game program beside it.
fn launcher_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("."))
}

fn game_exe() -> PathBuf {
    setup::root().join(setup::GAME).join(setup::EXE)
}

fn settings_path() -> PathBuf {
    setup::root().join("nstrike.toml")
}

/// What the install's thread reports.
enum Msg {
    Failed(String),
    /// installed (and the game started: the launcher closes)
    Installed { played: bool },
}

/// An action waiting for the player's yes.
#[derive(Clone, Copy)]
enum Ask {
    Restore,
    Defaults,
}

struct App {
    tab: usize,
    cfg: files::Settings,
    /// the port's settings as in nstrike.toml (the defaults without one)
    s: Settings,
    backups: Vec<String>,
    backup: usize,
    status: String,
    error: bool,
    busy: bool,
    ask: Option<Ask>,
    display: (u32, u32),
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
}

impl App {
    fn new(ctx: &egui::Context) -> App {
        let (tx, rx) = channel();
        let mut app = App {
            tab: 0,
            cfg: files::Settings::load(&launcher_dir()),
            s: Settings::default(),
            backups: Vec::new(),
            backup: 0,
            status: "Ready.".into(),
            error: false,
            busy: false,
            ask: None,
            display: desktop(),
            tx,
            rx,
            ctx: ctx.clone(),
        };
        app.load_settings();
        app.refresh_backups();
        app
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        self.status = text.into();
        self.error = error;
    }

    fn load_settings(&mut self) {
        self.s = match std::fs::read_to_string(settings_path()) {
            Ok(text) => {
                let mut wrong = Vec::new();
                let s = settings::parse(&text, |w| wrong.push(w));
                if let Some(w) = wrong.first() {
                    self.say(format!("nstrike.toml, {w}: the default is used."), true);
                }
                s
            }
            Err(_) => Settings::default(),
        };
    }

    /// Write nstrike.toml as the game does (`settings::render`); `game_files` is made first.
    fn save_settings(&mut self) {
        let path = settings_path();
        let r = std::fs::create_dir_all(setup::root()).and_then(|()| files::write_atomic(&path, settings::render(&self.s).as_bytes()));
        match r {
            Ok(()) => self.say("Saved. The game uses it at its next start.", false),
            Err(e) => self.say(format!("Cannot save {}: {e}", path.display()), true),
        }
    }

    fn refresh_backups(&mut self) {
        self.backups = files::list_backups(&launcher_dir().join(files::BACKUP_DIR));
        self.backup = self.backup.min(self.backups.len().saturating_sub(1));
    }

    /// Install from the chosen image (or one found where the game looks) on a thread of its
    /// own; then start the game with `play`.
    fn install(&mut self, play: bool) {
        if let Err(e) = self.cfg.save(&launcher_dir()) {
            self.say(format!("Cannot save the launcher's settings: {e}"), true);
        }
        if game_exe().is_file() {
            if play {
                self.play();
            }
            return;
        }
        let image = self.cfg.image.trim().to_string();
        if !image.is_empty() && !Path::new(&image).is_file() {
            return self.say(format!("The CD image is not there: {image}"), true);
        }
        self.busy = true;
        self.say("Installing the game from the CD image: the game, its worlds and videos (about 450 MB)...", false);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let root = setup::root();
            let r = if image.is_empty() {
                // as the game would: an image in game_files or beside the program
                setup::game_exe(&root).map(drop)
            } else {
                std::fs::create_dir_all(&root)
                    .map_err(|e| format!("{}: {e}", root.display()))
                    .and_then(|()| setup::install(Path::new(&image), &root.join(setup::GAME)))
                    .and_then(|()| setup::check(&game_exe()))
            };
            let _ = tx.send(match r {
                Ok(()) => Msg::Installed { played: play },
                Err(e) => Msg::Failed(e),
            });
            ctx.request_repaint();
        });
    }

    /// Start the game and close.
    fn play(&mut self) {
        let program = launcher_dir().join(GAME);
        if !program.is_file() {
            return self.say(format!("The game's program is missing: {}", program.display()), true);
        }
        match Command::new(&program).current_dir(launcher_dir()).spawn() {
            Ok(_) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.say(format!("Cannot start {}: {e}", program.display()), true),
        }
    }

    fn messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.busy = false;
            match msg {
                Msg::Failed(e) => self.say(e, true),
                Msg::Installed { played: true } => self.play(),
                Msg::Installed { played: false } => self.say("The game is installed.", false),
            }
        }
    }

    fn game_tab(&mut self, ui: &mut egui::Ui) {
        section(ui, "Installation");
        let exe = game_exe();
        if exe.is_file() {
            let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
            note(ui, &format!("Installed in {}", std::path::absolute(&dir).unwrap_or(dir).display()));
        } else {
            note(ui, "Choose an image of your Nuclear Strike CD (.bin, .iso, .img). The game is copied from it at the first Play; the image is not changed. With nothing chosen the game looks for one in game_files and beside the launcher.");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.cfg.image).desired_width(ui.available_width() - 110.0).hint_text("No image chosen"));
                if button(ui, "Browse").clicked()
                    && let Some(p) = rfd::FileDialog::new().add_filter("CD image", &["bin", "iso", "img"]).pick_file()
                {
                    self.cfg.image = p.display().to_string();
                }
            });
            if button(ui, "Install").clicked() {
                self.install(false);
            }
        }
        ui.add_space(8.0);
        section(ui, "Folders");
        ui.horizontal(|ui| {
            if button(ui, "Game files").clicked() {
                let dir = setup::root();
                if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| open_folder(&dir)) {
                    self.say(format!("Cannot open {}: {e}", dir.display()), true);
                }
            }
            if button(ui, "Launcher").clicked()
                && let Err(e) = open_folder(&launcher_dir())
            {
                self.say(format!("Cannot open the folder: {e}"), true);
            }
        });
        note(ui, "nstrike.log beside the launcher holds the game's messages: send it with a report.");
        ui.add_space(8.0);
        section(ui, "In the game");
        for (key, what) in [
            ("F10", "these settings and the gamepad's buttons"),
            ("F12", "frames a second"),
            ("Esc", "the game's own menu (Config: sound, controls)"),
        ] {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(56.0, 18.0), Sense::hover());
                ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, key, theme::display(14.0), theme::YELLOW);
                note(ui, what);
            });
        }
    }

    fn display_tab(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.s;
        section(ui, "Display");
        row(ui, "Resolution", "The window's size at the start; Auto: 1280x960 at the desktop's scale.", |ui| {
            let mut sizes = vec![None];
            sizes.extend(SIZES.iter().filter(|&&(w, h)| w <= self.display.0 && h <= self.display.1).map(|&z| Some(z)));
            if !sizes.contains(&s.window) {
                sizes.push(s.window);
            }
            let items: Vec<_> = sizes.into_iter().map(|z| (z, z.map_or("Auto".into(), |(w, h)| format!("{w} x {h}")))).collect();
            choice(ui, "window", &mut s.window, &items);
        });
        row(ui, "Fullscreen", "Borderless over the whole display.", |ui| switch(ui, &mut s.fullscreen));
        row(ui, "Widescreen", "Missions as wide as the window; the HUD stays in the 4:3 middle.", |ui| switch(ui, &mut s.widescreen));
        row(ui, "Frame rate", "Pictures a second. The game's logic runs at 60 a second; the pictures between are interpolated.", |ui| {
            let mut rates = vec![FrameRate::Display];
            rates.extend(RATES.iter().map(|&n| FrameRate::Fps(n)));
            rates.push(FrameRate::Unlimited);
            if !rates.contains(&s.frame_rate) {
                rates.insert(rates.len() - 1, s.frame_rate);
            }
            let items: Vec<_> = rates
                .into_iter()
                .map(|r| {
                    let text = match r {
                        FrameRate::Display => "Display".to_string(),
                        FrameRate::Unlimited => "Unlimited".to_string(),
                        FrameRate::Fps(n) => n.to_string(),
                    };
                    (r, text)
                })
                .collect();
            choice(ui, "rate", &mut s.frame_rate, &items);
        });
        row(ui, "VSync", "The picture changes only at the display's refresh: no tearing.", |ui| switch(ui, &mut s.vsync));
        row(ui, "Show frame rate", "Frames a second and a frame time graph in the top left corner (F12).", |ui| switch(ui, &mut s.show_fps));
        ui.add_space(6.0);
        section(ui, "Quality");
        row(ui, "Anti-aliasing", "Multisampling: smooth edges.", |ui| {
            let items: Vec<_> = MSAA_CHOICES.iter().map(|&n| (n, if n == 0 { "Off".into() } else { format!("{n}x") })).collect();
            choice(ui, "msaa", &mut s.msaa, &items);
        });
        row(ui, "Textures", "Texture filtering where the game filters.", |ui| {
            let items: Vec<_> = FILTER_CHOICES
                .iter()
                .map(|&n| {
                    let text = match n {
                        0 => "Original".to_string(),
                        1 => "Trilinear".to_string(),
                        n => format!("Anisotropic {n}x"),
                    };
                    (n, text)
                })
                .collect();
            choice(ui, "filter", &mut s.texture_filter, &items);
        });
    }

    fn effects_tab(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.s;
        section(ui, "Effects");
        row(ui, "Depth buffer", "No triangles in front of nearer ones (the game sorts by itself, with mistakes).", |ui| switch(ui, &mut s.depth_buffer));
        row(ui, "Ambient occlusion", "Corners and the ground under things get darker.", |ui| switch(ui, &mut s.ambient_occlusion));
        row(ui, "Dynamic lights", "Muzzle flashes and explosions light what is near them.", |ui| switch(ui, &mut s.dynamic_lights));
        row(ui, "Lit smoke", "Smoke near fire takes its light (with the dynamic lights).", |ui| {
            ui.add_enabled_ui(s.dynamic_lights, |ui| switch(ui, &mut s.lit_smoke));
        });
        row(ui, "Shadows", "The sun casts shadows.", |ui| switch(ui, &mut s.shadows));
        row(ui, "Shadow quality", "Low: only what is on screen casts (fastest). Ultra: sharp edges.", |ui| {
            let items: Vec<_> = ShadowQuality::ALL.iter().map(|&q| (q, capital(q.name()))).collect();
            ui.add_enabled_ui(s.shadows, |ui| choice(ui, "shadow", &mut s.shadow_quality, &items));
        });
        row(ui, "Bloom", "A soft glow around fire and explosions.", |ui| switch(ui, &mut s.bloom));
        row(ui, "Heat shimmer", "The air wavers above fire and explosions.", |ui| switch(ui, &mut s.heat_shimmer));
        row(ui, "Particles", "Sparks and debris fly from explosions.", |ui| switch(ui, &mut s.particles));
        row(ui, "Terrain tone", "The ground's tiles meet their neighbours in the same tone (no chequerboard).", |ui| switch(ui, &mut s.terrain_tone));
        ui.add_space(10.0);
        if button(ui, "All settings to their defaults").clicked() {
            self.ask = Some(Ask::Defaults);
        }
    }

    fn saves_tab(&mut self, ui: &mut egui::Ui) {
        section(ui, "Backups");
        note(ui, &format!("The game's save (pilots, progress, its Config), the port's settings and the gamepad's buttons, kept in {} beside the launcher. Close the game first.", files::BACKUP_DIR));
        if button(ui, "Back up now").clicked() {
            let backups = launcher_dir().join(files::BACKUP_DIR);
            match files::backup(&setup::root(), &backups) {
                Ok(p) => self.say(format!("Backup made: {}", files::backup_label(&p.file_name().unwrap_or_default().to_string_lossy())), false),
                Err(e) => self.say(format!("Backup failed: {e}"), true),
            }
            self.refresh_backups();
            self.backup = 0;
        }
        ui.horizontal(|ui| {
            let shown = self.backups.get(self.backup).map_or_else(|| "No backups yet".into(), |n| files::backup_label(n));
            ComboBox::from_id_salt("backups").selected_text(shown).width(300.0).show_ui(ui, |ui| {
                for (i, name) in self.backups.iter().enumerate() {
                    ui.selectable_value(&mut self.backup, i, files::backup_label(name));
                }
            });
            ui.add_enabled_ui(!self.backups.is_empty(), |ui| {
                if button(ui, "Restore").clicked() {
                    self.ask = Some(Ask::Restore);
                }
            });
        });
    }

    fn confirmed(&mut self, ask: Ask) {
        match ask {
            Ask::Restore => {
                let backups = launcher_dir().join(files::BACKUP_DIR);
                let r = match self.backups.get(self.backup) {
                    Some(name) => files::restore(&backups, name, &setup::root()),
                    None => return,
                };
                match r {
                    Ok(n) => self.say(format!("Restored {n} files; the ones replaced were backed up first."), false),
                    Err(e) => self.say(format!("Restore failed: {e}"), true),
                }
                self.refresh_backups();
                self.load_settings();
            }
            Ask::Defaults => {
                self.s = Settings::default();
                self.save_settings();
            }
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ask else { return };
        let text = match ask {
            Ask::Restore => "Close the game first. Restore this backup? The files it replaces are backed up before.",
            Ask::Defaults => "Put all of the port's settings (Display, Effects) back to their defaults?",
        };
        let mut answer = None;
        let frame = egui::Frame::new().fill(theme::BLACK).stroke(egui::Stroke::new(1.5, theme::GREEN)).inner_margin(20);
        let modal = egui::Modal::new(egui::Id::unique("ask")).frame(frame).show(ctx, |ui| {
            ui.set_width(420.0);
            section(ui, "Please confirm");
            ui.add_space(4.0);
            ui.label(text);
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::red_button(ui, "Yes", vec2(100.0, 40.0)).clicked() {
                    answer = Some(true);
                }
                if button(ui, "No").clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() {
            answer = Some(false);
        }
        if let Some(yes) = answer {
            self.ask = None;
            if yes {
                self.confirmed(ask);
            }
        }
    }
}

fn open_folder(dir: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) { "explorer.exe" } else { "xdg-open" };
    Command::new(program).arg(dir).spawn().map(drop)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A setting's row: its name in a column of its own (what it does when pointed at), the
/// control beside it.
fn row(ui: &mut egui::Ui, name: &str, what: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (rect, label) = ui.allocate_exact_size(vec2(190.0, 26.0), Sense::hover());
        ui.painter().text(rect.left_center() + vec2(2.0, 0.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(15.0), theme::WHITE);
        label.on_hover_text(what);
        control(ui);
    });
}

/// On or off, as the F10 menu shows it: the word in yellow (on) or dim green (off).
fn switch(ui: &mut egui::Ui, on: &mut bool) {
    let text = if *on { RichText::new("On").color(theme::YELLOW) } else { RichText::new("Off").color(theme::TEXT_DIM) };
    let r = ui.add(egui::Checkbox::new(on, text.font(theme::display(14.0))));
    r.on_hover_cursor(egui::CursorIcon::PointingHand);
}

fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, value: &mut T, items: &[(T, String)]) {
    let shown = items.iter().find(|i| i.0 == *value).map_or(String::new(), |i| i.1.clone());
    ComboBox::from_id_salt(id).selected_text(RichText::new(shown).color(theme::YELLOW)).height(320.0).show_ui(ui, |ui| {
        for (v, name) in items {
            ui.selectable_value(value, *v, name);
        }
    });
}

#[cfg(windows)]
fn desktop() -> (u32, u32) {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    if unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0 {
        (mode.dmPelsWidth, mode.dmPelsHeight)
    } else {
        (u32::MAX, u32::MAX)
    }
}

#[cfg(not(windows))]
fn desktop() -> (u32, u32) {
    (u32::MAX, u32::MAX)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.messages();
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.busy {
                // installing: closing waits for it
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.say("Please wait until the game is installed.", false);
            } else {
                let _ = self.cfg.save(&launcher_dir());
            }
        }
        let t = ctx.input(|i| i.time);
        ctx.request_repaint_after(std::time::Duration::from_millis(33));

        let full = ui.max_rect();
        theme::background(ui.painter(), full);
        let m = 16.0;
        let inner = full.shrink(m);
        let p = ui.painter().clone();

        // the left column, as the front end's: radar, the menu box, the red button
        let col = 184.0;
        let radar = Rect::from_min_size(inner.left_top(), vec2(col, 170.0));
        let items = TABS.len() as f32;
        let menu = Rect::from_min_size(pos2(inner.left(), radar.bottom() + 18.0), vec2(col, items * 32.0 + 20.0));
        let play = Rect::from_min_max(pos2(inner.left() + 14.0, inner.bottom() - 52.0), pos2(inner.left() + col - 14.0, inner.bottom()));
        // the right side: the big box, the status box under it
        let panel = Rect::from_min_max(pos2(inner.left() + col + 26.0, inner.top()), pos2(inner.right(), inner.bottom() - 62.0));
        let status = Rect::from_min_max(pos2(panel.left() + 40.0, inner.bottom() - 42.0), pos2(panel.right() - 40.0, inner.bottom() - 4.0));

        theme::link(&p, pos2(radar.center().x, radar.bottom()), pos2(menu.center().x, menu.top()));
        theme::link(&p, pos2(menu.center().x, menu.bottom()), pos2(play.center().x, play.top()));
        theme::link(&p, pos2(menu.right(), menu.center().y), pos2(panel.left(), menu.center().y));
        theme::link(&p, pos2(status.center().x, panel.bottom()), pos2(status.center().x, status.top()));
        theme::radar(&p, radar, t);
        theme::frame(&p, menu);
        theme::frame(&p, panel);
        theme::frame(&p, status);

        ui.scope_builder(egui::UiBuilder::new().max_rect(menu.shrink(10.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_enabled_ui(!self.busy, |ui| {
                for (i, name) in TABS.iter().enumerate() {
                    if theme::menu_item(ui, name, vec2(menu.width() - 20.0, 32.0), self.tab == i).clicked() {
                        self.tab = i;
                    }
                }
            });
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(play), |ui| {
            ui.add_enabled_ui(!self.busy, |ui| {
                if theme::red_button(ui, "Play", play.size()).clicked() {
                    self.install(true);
                }
            });
        });

        let content = panel.shrink2(vec2(24.0, 16.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("NUCLEAR STRIKE").font(theme::display(26.0)).color(theme::WHITE));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(concat!("Launcher v", env!("CARGO_PKG_VERSION"))).color(theme::TEXT_DIM));
                });
            });
            ui.add_space(6.0);
            let before = self.s.clone();
            ui.add_enabled_ui(!self.busy, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                    0 => self.game_tab(ui),
                    1 => self.display_tab(ui),
                    2 => self.effects_tab(ui),
                    _ => self.saves_tab(ui),
                });
            });
            if self.s != before {
                self.save_settings();
            }
        });

        ui.scope_builder(egui::UiBuilder::new().max_rect(status.shrink2(vec2(14.0, 0.0))), |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if self.busy {
                    ui.spinner();
                }
                let color = if self.error { Color32::from_rgb(255, 80, 70) } else { theme::WHITE };
                ui.add(egui::Label::new(RichText::new(&self.status).color(color)).truncate());
            });
        });
        self.dialogs(&ctx);
    }
}
