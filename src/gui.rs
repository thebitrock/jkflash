//! Native window (egui). Device I/O runs on worker threads; the UI only reads shared state.
//! The worker repeats every check itself (flash_session), so the window cannot skip one.

#[path = "i18n.rs"]
mod i18n;

use eframe::egui::{self, Align, Color32, FontFamily, Layout, RichText, vec2};
use i18n::{Block, Lang};
use jkflash::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Phase { Idle, Flashing, Done, Failed, Cancelled }

struct Run {
    phase: Phase,
    sent: usize,
    n: usize,
    msg: String,
    log: Vec<String>,
    t0: Option<Instant>,
    t1: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq)]
enum Dialog { ConfirmFlash, ConfirmCancel, CloseBlocked }

type DevAnswer = Result<Option<Device>, String>;

struct App {
    lang: Lang,
    show_guide: bool,
    guide_step: usize, // the step the guide last scrolled to
    path_text: String, // the editable field
    path: String,      // the file `img` was loaded from
    img: Option<Result<Image, String>>,
    ports: Vec<PortInfo>,
    port: String,
    slave: u8,
    dev: Option<DevAnswer>,
    probing: Option<Receiver<DevAnswer>>,
    confirm: String,
    ov: Overrides,
    checklist: [bool; 3], // step 3, cleared for every attempt
    dialog: Option<Dialog>,
    was_busy: bool,
    run: Arc<Mutex<Run>>,
    cancel: Arc<AtomicBool>,
}

const SIDE_BTN: f32 = 96.0;
const ACCENT: Color32 = Color32::from_rgb(53, 132, 228);
const DESTRUCTIVE: Color32 = Color32::from_rgb(192, 28, 40);

pub fn run() {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("JK-BMS Flasher")
            .with_app_id("jkflash")
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([580.0, 520.0]),
        ..Default::default()
    };
    let r = eframe::run_native("JK-BMS Flasher", opts, Box::new(|cc| {
        setup_look(&cc.egui_ctx);
        Ok(Box::new(App::new()))
    }));
    if let Err(e) = r {
        eprintln!("cannot open the window: {e}\nUse the command line instead: jkflash --help");
        std::process::exit(1);
    }
}

/// The platform UI font (regular + bold) from well-known paths; None = keep egui's built-in.
fn system_font() -> Option<(egui::FontData, egui::FontData)> {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let (segoe, segoe_b) = (format!(r"{win}\Fonts\segoeui.ttf"), format!(r"{win}\Fonts\segoeuib.ttf"));
    // (regular, bold); a variable font is listed twice and gets its weight set below.
    let candidates: [(&str, &str); 9] = [
        (&segoe, &segoe_b),
        ("/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/SFNS.ttf"),
        ("/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf", "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf"),
        ("/usr/share/fonts/truetype/adwaita-sans/AdwaitaSans-Regular.ttf", "/usr/share/fonts/truetype/adwaita-sans/AdwaitaSans-Regular.ttf"),
        ("/usr/share/fonts/abattis-cantarell-vf-fonts/Cantarell-VF.otf", "/usr/share/fonts/abattis-cantarell-vf-fonts/Cantarell-VF.otf"),
        ("/usr/share/fonts/cantarell/Cantarell-VF.otf", "/usr/share/fonts/cantarell/Cantarell-VF.otf"),
        ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
    ];
    let with_weight = |d: egui::FontData, w: f32| {
        let Some(axis) = d.variation_axes().into_iter().find(|a| a.tag == *b"wght") else { return d };
        let mut t = d.tweak.clone();
        t.coords = egui::epaint::text::VariationCoords::new([("wght", w.clamp(axis.range.min, axis.range.max))]);
        d.tweak(t)
    };
    candidates.iter().find_map(|(r, b)| {
        let reg = egui::FontData::from_owned(std::fs::read(r).ok()?);
        let bold = std::fs::read(b).map(egui::FontData::from_owned).unwrap_or_else(|_| reg.clone());
        Some((with_weight(reg, 400.0), with_weight(bold, 700.0)))
    })
}

fn setup_look(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let builtin = fonts.families[&FontFamily::Proportional].clone();
    let mut bold = builtin.clone();
    if let Some((reg, b)) = system_font() {
        fonts.font_data.insert("ui".into(), Arc::new(reg));
        fonts.font_data.insert("ui-bold".into(), Arc::new(b));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into());
        bold.insert(0, "ui-bold".into());
    }
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|s| {
        use egui::{FontId, TextStyle::*};
        s.text_styles = [
            (Heading, FontId::new(18.0, FontFamily::Name("bold".into()))),
            (Body, FontId::proportional(14.5)),
            (Button, FontId::proportional(14.5)),
            (Small, FontId::proportional(12.5)),
            (Monospace, FontId::monospace(12.5)),
        ].into();
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 5.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.icon_width = 18.0;
        s.spacing.icon_width_inner = 10.0;
        let dark = s.visuals.dark_mode;
        let (text, border) = if dark { (Color32::from_gray(225), Color32::from_gray(72)) } else { (Color32::from_gray(30), Color32::from_gray(190)) };
        let w = &mut s.visuals.widgets;
        for v in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            v.corner_radius = 6.into();
            v.expansion = 0.0;
        }
        w.noninteractive.fg_stroke.color = text;
        w.inactive.fg_stroke.color = text;
        w.inactive.bg_stroke = egui::Stroke::new(1.0, border);
        w.noninteractive.bg_stroke = egui::Stroke::new(1.0, border);
        s.visuals.extreme_bg_color = if dark { Color32::from_gray(36) } else { Color32::WHITE }; // text fields
        s.visuals.panel_fill = if dark { Color32::from_gray(30) } else { Color32::from_gray(246) };
        s.visuals.selection.bg_fill = ACCENT;
        s.visuals.selection.stroke.color = Color32::WHITE;
    });
}

fn stamp() -> String {
    let t = now_ms() / 1000 % 86400;
    format!("{:02}:{:02}:{:02} UTC", t / 3600, t / 60 % 60, t % 60)
}

/// "/dev/ttyUSB0 — RS485 adapter (FT2232 channel A)" instead of the raw USB descriptor.
fn port_label(l: Lang, p: &PortInfo) -> String {
    // lib's label: "USB vid:pid ifN <product> <serial>"
    let product = p.label.strip_prefix("USB ").and_then(|r| r.splitn(3, ' ').nth(2))
        .map(|r| r.rsplit_once(' ').map_or(r, |(a, _)| a).trim().to_string()).filter(|s| !s.is_empty());
    let what = if p.adapter { l.t("RS485 adapter (FT2232 channel A)", "перетворювач RS485 (FT2232, канал A)").into() }
        else { product.unwrap_or_else(|| p.label.clone()) };
    format!("{} — {what}", p.name)
}

fn ok_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(87, 227, 137) } else { Color32::from_rgb(38, 132, 85) }
}
fn err_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(255, 123, 99) } else { Color32::from_rgb(192, 28, 40) }
}
fn notice_colors(ui: &egui::Ui) -> (Color32, Color32) {
    if ui.visuals().dark_mode { (Color32::from_rgb(44, 40, 30), Color32::from_rgb(92, 78, 40)) }
    else { (Color32::from_rgb(253, 246, 227), Color32::from_rgb(230, 205, 140)) }
}

fn bold(t: impl Into<String>) -> RichText { RichText::new(t).family(FontFamily::Name("bold".into())) }

/// A numbered form section: "1  Firmware" over a group box. `current` = the guide's highlighted step.
fn section(ui: &mut egui::Ui, n: usize, title: &str, current: bool, add: impl FnOnce(&mut egui::Ui)) {
    let col = if current { ACCENT } else { ui.visuals().text_color() };
    ui.label(bold(format!("{n}   {title}")).color(col));
    let fill = if ui.visuals().dark_mode { Color32::from_gray(38) } else { Color32::WHITE };
    let mut f = egui::Frame::group(ui.style()).fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 8));
    if current { f = f.stroke(egui::Stroke::new(1.5, ACCENT)) }
    f.show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(6.0);
}

/// A form row: fixed-width label column, then the controls.
fn row(ui: &mut egui::Ui, lw: f32, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(lw, ui.spacing().interact_size.y), Layout::left_to_right(Align::Center), |ui| { ui.set_min_width(lw); ui.label(label); });
        add(ui);
    });
}

/// A note under a row, aligned with the controls.
fn note(ui: &mut egui::Ui, lw: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        ui.add_space(lw + ui.spacing().item_spacing.x);
        ui.horizontal_wrapped(|ui| { ui.spacing_mut().item_spacing.x = 4.0; add(ui) });
    });
}

fn mmss(s: u64) -> String { format!("{}:{:02}", s / 60, s % 60) }

fn capitalized(s: &str) -> String {
    let mut m = s.to_string();
    if let Some(c) = m.get_mut(0..1) { c.make_ascii_uppercase() }
    m
}

impl App {
    fn new() -> Self {
        let mut a = App {
            lang: Lang::from_env(), show_guide: true, guide_step: 0,
            path_text: String::new(), path: String::new(), img: None, ports: vec![], port: String::new(), slave: 1,
            dev: None, probing: None, confirm: String::new(), ov: Overrides::default(), checklist: [false; 3], dialog: None, was_busy: false,
            run: Arc::new(Mutex::new(Run { phase: Phase::Idle, sent: 0, n: 0, msg: String::new(), log: vec![], t0: None, t1: None })),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        a.refresh_ports();
        a
    }

    fn lw(&self) -> f32 { match self.lang { Lang::En => 72.0, Lang::Uk => 104.0 } }

    fn refresh_ports(&mut self) {
        self.ports = ports();
        if !self.ports.iter().any(|p| p.name == self.port) {
            let adapters: Vec<_> = self.ports.iter().filter(|p| p.adapter).collect();
            self.port = if adapters.len() == 1 { adapters[0].name.clone() } else { String::new() }; // never guess between several
            self.dev = None;
        }
    }

    fn set_image(&mut self, path: String) {
        let img = Image::load(&path);
        match &img {
            Ok(i) => { let x = Xmodem::new(i.body()); self.log(&format!("loaded {path}: {} V{}, {} blocks, block 1 {} …", i.model, i.version, x.n, crate::hexs(&x.block(0)[..12]))) }
            Err(e) => self.log(&format!("{path}: {e}")),
        }
        self.img = Some(img);
        self.path_text = path.clone();
        self.path = path;
        self.dev = None; // the verdict depends on the image
        self.confirm.clear();
        let mut r = self.run.lock().unwrap();
        if r.phase != Phase::Flashing { r.phase = Phase::Idle; r.n = 0; r.msg.clear() }
    }

    fn log(&self, line: &str) {
        self.run.lock().unwrap().log.push(format!("{}  {line}", stamp()));
    }

    fn fail(&self, msg: String) {
        self.log(&format!("FAILED: {msg}"));
        let mut r = self.run.lock().unwrap();
        r.phase = Phase::Failed; r.msg = msg; r.n = 0; r.sent = 0; r.t0 = None;
    }

    /// Why "Flash" is disabled (the next step for the user); None = ready.
    fn blocker(&self) -> Option<String> {
        let l = self.lang;
        let img = match &self.img {
            Some(Ok(i)) => i,
            Some(Err(_)) => return Some(l.t("Choose a valid firmware file.", "Виберіть придатний файл прошивки.").into()),
            None => return Some(l.t("Choose a firmware file.", "Виберіть файл прошивки.").into()),
        };
        if self.port.is_empty() { return Some(l.t("Select the serial port.", "Виберіть послідовний порт.").into()) }
        if self.probing.is_some() { return Some(l.t("Reading the device…", "Зчитування пристрою…").into()) }
        if img.known.is_none() && !self.ov.unknown_image {
            return Some(l.t("Unknown image: use an official file (or the override in Advanced).", "Невідомий образ: використайте офіційний файл (або виняток у «Розширених»).").into())
        }
        match &self.dev {
            Some(Ok(Some(d))) => match check_device(d, img) {
                Check::Ok => {}
                Check::Downgrade(_) if self.ov.downgrade => {}
                Check::Downgrade(_) => return Some(l.t("Not a newer version: allow it in Advanced if intended.", "Версія не новіша: дозвольте це в «Розширених», якщо так задумано.").into()),
                Check::Refuse(_) => return Some(l.t("This firmware does not fit the device.", "Ця прошивка не підходить до пристрою.").into()),
            },
            _ if self.ov.no_answer => {} // flash_session still checks a board that does answer
            None => return Some(l.t("Click Read device to check compatibility.", "Натисніть «Зчитати пристрій», щоб перевірити сумісність.").into()),
            _ => return Some(l.t("The device did not answer.", "Пристрій не відповів.").into()),
        }
        if self.checklist != [true; 3] { return Some(l.t("Tick the three checks in step 3.", "Позначте три пункти в кроці 3.").into()) }
        if self.confirm != img.model { return Some(format!("{} {}.", l.t("Type", "Введіть"), img.model)) }
        None
    }

    /// The guide step that matches the form state (1..=5).
    fn current_step(&self, phase: Phase) -> usize {
        match phase {
            Phase::Flashing => return 4,
            Phase::Done | Phase::Failed | Phase::Cancelled => return 5,
            Phase::Idle => {}
        }
        let Some(Ok(img)) = &self.img else { return 1 };
        if img.known.is_none() && !self.ov.unknown_image { return 1 }
        let dev_ok = match &self.dev {
            Some(Ok(Some(d))) => match check_device(d, img) { Check::Ok => true, Check::Downgrade(_) => self.ov.downgrade, Check::Refuse(_) => false },
            _ => self.ov.no_answer,
        };
        if self.port.is_empty() || self.probing.is_some() || !dev_ok { return 2 }
        if self.checklist != [true; 3] { return 3 }
        4
    }

    fn start_probe(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (port, slave, ctx) = (self.port.clone(), self.slave, ctx.clone());
        std::thread::spawn(move || {
            let r = open(&port).map_err(|e| format!("{port}: {e}")).and_then(|mut p| probe(&mut *p, slave).map_err(|e| e.to_string()));
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.probing = Some(rx);
        self.dev = None;
    }

    fn start_flash(&mut self, ctx: &egui::Context) {
        if self.blocker().is_some() { return } // the form may have changed since the click
        let l = self.lang;
        let Some(Ok(shown)) = &self.img else { return };
        let img = match Image::load(&self.path) { // the file may have changed on disk
            Ok(i) => i,
            Err(e) => return self.fail(format!("{} {e}", l.t("Cannot re-read the firmware file:", "Не вдалося повторно прочитати файл прошивки:"))),
        };
        if img.model != shown.model || img.version != shown.version || img.model != self.confirm {
            return self.fail(format!("{} ({} V{} ≠ {} V{})",
                l.t("The firmware file changed on disk. Choose it again.", "Файл прошивки змінився на диску. Виберіть його ще раз."),
                img.model, img.version, shown.model, shown.version));
        }
        self.checklist = [false; 3]; // ticked again for every attempt
        let (path, port, slave, ov) = (self.path.clone(), self.port.clone(), self.slave, self.ov);
        self.cancel.store(false, Ordering::SeqCst);
        {
            let mut r = self.run.lock().unwrap();
            r.phase = Phase::Flashing; r.sent = 0; r.n = Xmodem::new(img.body()).n; r.msg.clear(); r.t0 = Some(Instant::now()); r.t1 = None;
        }
        self.log(&format!("flash start: {} V{} -> {port}, address {slave}, {ov:?}", img.model, img.version));
        let (run, cancel, ctx) = (self.run.clone(), self.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let t = Timeouts { start: Duration::from_secs(120), block: Duration::from_secs(10), verify: Duration::from_secs(30) };
            let say = |m: &str| { run.lock().unwrap().log.push(format!("{}  {m}", stamp())); ctx.request_repaint(); };
            let r = flash_session(&img, &path, &port, slave, ov, &t, &format!("{path}.flash.log"),
                &mut |m| say(m),
                &mut |s, n| { let mut r = run.lock().unwrap(); r.sent = s; r.n = n; ctx.request_repaint(); },
                &|| cancel.load(Ordering::SeqCst));
            let mut st = run.lock().unwrap();
            st.t1 = Some(Instant::now());
            match r {
                Ok(()) => { st.phase = Phase::Done; st.msg.clear() }
                Err(e) => {
                    st.phase = if cancel.load(Ordering::SeqCst) { Phase::Cancelled } else { Phase::Failed };
                    st.log.push(format!("{}  FAILED: {e}", stamp()));
                    st.msg = e;
                }
            }
            ctx.request_repaint();
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, guide_fits: bool) {
        let l = self.lang;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(bold(l.t("JK-BMS firmware update", "Оновлення прошивки JK-BMS")).size(16.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("lang").selected_text(self.lang.name()).show_ui(ui, |ui| {
                    for x in [Lang::En, Lang::Uk] { ui.selectable_value(&mut self.lang, x, x.name()); }
                });
                let mut shown = self.show_guide && guide_fits;
                if ui.toggle_value(&mut shown, l.t("Guide", "Інструкція")).clicked() {
                    self.show_guide = shown;
                    if shown && !guide_fits { // make room for the side panel
                        let h = ui.ctx().content_rect().height();
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(1100.0, h)));
                    }
                }
            });
        });
        ui.add_space(2.0);
    }

    fn form(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, cur: usize) {
        let (l, lw) = (self.lang, self.lw());
        let (ok, err) = (ok_color(ui), err_color(ui));
        let titles = i18n::guide(l).1;
        section(ui, 1, titles[0].title, cur == 1, |ui| {
            row(ui, lw, l.t("File", "Файл"), |ui| {
                let w = ui.available_width() - SIDE_BTN - ui.spacing().item_spacing.x - 8.0; // TextEdit adds its own 4 pt margins
                let r = ui.add(egui::TextEdit::singleline(&mut self.path_text)
                    .hint_text(l.t("Choose a .jkbms file or drop it here", "Виберіть файл .jkbms або перетягніть його сюди")).desired_width(w));
                if r.lost_focus() && self.path_text.trim() != self.path {
                    let p = self.path_text.trim().to_string();
                    if p.is_empty() { self.img = None; self.path.clear(); self.dev = None; self.confirm.clear() } else { self.set_image(p) }
                }
                if ui.add_sized([SIDE_BTN, ui.spacing().interact_size.y], egui::Button::new(l.t("Browse…", "Огляд…"))).clicked() {
                    let mut d = rfd::FileDialog::new().add_filter(l.t("JK-BMS firmware", "Прошивка JK-BMS"), &["jkbms", "bin"])
                        .set_title(l.t("Choose firmware", "Виберіть прошивку"));
                    let start = std::path::Path::new(&self.path).parent().map(|p| p.to_path_buf()).filter(|p| p.is_dir())
                        .or_else(|| std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| std::path::Path::new(&h).join("Downloads")).filter(|p| p.is_dir()));
                    if let Some(s) = start { d = d.set_directory(s) }
                    if let Some(p) = d.pick_file() { self.set_image(p.to_string_lossy().into_owned()) }
                }
            });
            match &self.img {
                Some(Ok(i)) => {
                    let x = Xmodem::new(i.body());
                    let mut t = format!("{} · {} V{} · {} {}, {} {}", i.model, l.t("firmware", "прошивка"), i.version,
                        i.body().len().div_ceil(1024), l.t("KB", "КБ"), x.n, l.t("blocks", "блоків"));
                    if i.validity_h > 0 { t += &format!(" · {} {} h", l.t("valid from build for", "дійсна від збирання"), i.validity_h) }
                    note(ui, lw, |ui| { ui.label(t); });
                    match i.known {
                        Some(k) => note(ui, lw, |ui| { ui.colored_label(ok, format!("{} {k}", l.t("Official image:", "Офіційний образ:"))); }),
                        None => note(ui, lw, |ui| { ui.colored_label(err, l.t("Unknown image — not one of the official files (corrupt, modified or other).", "Невідомий образ — це не один з офіційних файлів (пошкоджений, змінений або інший).")); }),
                    }
                }
                Some(Err(e)) => note(ui, lw, |ui| {
                    ui.colored_label(err, l.t("Not a usable firmware file:", "Файл не придатний як прошивка:"));
                    ui.colored_label(err, e);
                }),
                None => {}
            }
        });
        section(ui, 2, titles[1].title, cur == 2, |ui| {
            row(ui, lw, l.t("Port", "Порт"), |ui| {
                let w = ui.available_width() - SIDE_BTN - ui.spacing().item_spacing.x;
                let sel = if self.ports.is_empty() { l.t("No serial ports found", "Послідовних портів не знайдено").to_string() }
                    else { self.ports.iter().find(|p| p.name == self.port).map(|p| port_label(l, p)).unwrap_or_else(|| l.t("Select a port", "Виберіть порт").into()) };
                let before = self.port.clone();
                let h = ui.spacing().interact_size.y;
                ui.allocate_ui_with_layout(vec2(w, h), Layout::left_to_right(Align::Center), |ui| ui.add_enabled_ui(!self.ports.is_empty(), |ui| {
                    egui::ComboBox::from_id_salt("port").width(w).truncate().selected_text(sel).show_ui(ui, |ui| {
                        for p in &self.ports {
                            ui.selectable_value(&mut self.port, p.name.clone(), port_label(l, p)).on_hover_text(&p.label);
                        }
                    });
                }));
                if before != self.port { self.dev = None }
                if ui.add_sized([SIDE_BTN, ui.spacing().interact_size.y], egui::Button::new(l.t("Refresh", "Оновити"))).clicked() { self.refresh_ports() }
            });
            if self.ports.is_empty() {
                note(ui, lw, |ui| { ui.weak(l.t("Connect the RS485 USB adapter, then click Refresh.", "Підключіть USB-перетворювач RS485 і натисніть «Оновити».")); });
            }
            row(ui, lw, l.t("Address", "Адреса"), |ui| {
                let before = self.slave;
                egui::ComboBox::from_id_salt("addr").width(64.0).selected_text(self.slave.to_string()).show_ui(ui, |ui| {
                    for a in 1..=15u8 { ui.selectable_value(&mut self.slave, a, a.to_string()); }
                }).response.on_hover_text(l.t("Pack address set by the DIP switches (1–15)", "Адреса пакета, задана DIP-перемикачами (1–15)"));
                if before != self.slave { self.dev = None }
                if ui.add_enabled(!self.port.is_empty() && self.probing.is_none(), egui::Button::new(l.t("Read device", "Зчитати пристрій"))).clicked() {
                    self.start_probe(ctx);
                }
                if self.probing.is_some() { ui.spinner(); ui.label(l.t("Reading…", "Зчитування…")); }
            });
            match &self.dev {
                Some(Ok(Some(d))) => note(ui, lw, |ui| {
                    ui.label(format!("{} {}, {} {}, {} V{}:", l.t("Found", "Знайдено"), d.model, l.t("hardware", "залізо"), d.hw, l.t("firmware", "прошивка"), d.fw));
                    match &self.img {
                        Some(Ok(i)) => match check_device(d, i) {
                            Check::Ok => { ui.colored_label(ok, l.t("compatible", "сумісна")); }
                            Check::Downgrade(why) => { ui.colored_label(err, format!("{} ({why})", l.t("not a newer version, needs the override in Advanced", "версія не новіша, потрібен виняток у «Розширених»"))); }
                            Check::Refuse(why) => { ui.colored_label(err, format!("{} ({why})", l.t("refused, this firmware would brick the board", "відмовлено, ця прошивка зіпсує плату"))); }
                        },
                        _ => { ui.weak(l.t("choose a firmware file to check compatibility", "виберіть файл прошивки, щоб перевірити сумісність")); }
                    }
                }),
                Some(Ok(None)) => note(ui, lw, |ui| { ui.colored_label(err, l.t("No answer from the BMS. Check the address and wiring.", "БМС не відповідає. Перевірте адресу і підключення.")); }),
                Some(Err(e)) => note(ui, lw, |ui| { ui.colored_label(err, l.t("Cannot read the device:", "Не вдалося зчитати пристрій:")); ui.colored_label(err, e); }),
                None => {}
            }
        });
        section(ui, 3, titles[2].title, cur == 3, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, t) in [
                l.t("Only this one pack is on the RS485 bus.", "На шині RS485 лише цей один пакет."),
                l.t("No load and no charger are connected.", "Навантаження і зарядний пристрій від'єднано."),
                l.t("Power will not be interrupted (stable B+/B− supply).", "Живлення не перерветься (стабільне живлення B+/B−)."),
            ].into_iter().enumerate() {
                ui.checkbox(&mut self.checklist[i], t);
            }
        });
        section(ui, 4, titles[3].title, cur == 4, |ui| {
            row(ui, lw, l.t("Confirm", "Підтвердити"), |ui| {
                let hint = match &self.img {
                    Some(Ok(i)) => format!("{} {}", l.t("type", "введіть"), i.model),
                    _ => l.t("type the model name", "введіть назву моделі").into(),
                };
                ui.add(egui::TextEdit::singleline(&mut self.confirm).hint_text(hint).desired_width(220.0));
                if matches!(&self.img, Some(Ok(i)) if i.model == self.confirm) { ui.colored_label(ok, l.t("matches", "збігається")); }
            });
            let n_on = [self.ov.no_answer, self.ov.downgrade, self.ov.unknown_image].iter().filter(|x| **x).count();
            let title = match n_on {
                0 => l.t("Advanced", "Розширені").to_string(),
                n => format!("{} — {} {n}", l.t("Advanced", "Розширені"), l.t("overrides on:", "увімкнено винятків:")),
            };
            egui::CollapsingHeader::new(RichText::new(title).color(if n_on > 0 { err } else { ui.visuals().text_color() }))
                .id_salt("advanced").show_unindented(ui, |ui| {
                for (v, name, why) in [
                    (&mut self.ov.no_answer, l.t("The device does not answer", "Пристрій не відповідає"),
                     l.t("For a board already in the bootloader. The model is NOT checked: you must match the model sticker on the board.",
                         "Для плати, що вже в завантажувачі. Модель НЕ перевіряється: ви самі звіряєте її з наліпкою на платі.")),
                    (&mut self.ov.downgrade, l.t("Allow the same or an older version", "Дозволити ту саму або старішу версію"),
                     l.t("The vendor tool refuses this. Model and hardware are still checked.",
                         "Програма виробника таке забороняє. Модель і залізо все одно перевіряються.")),
                    (&mut self.ov.unknown_image, l.t("Allow an unknown image", "Дозволити невідомий образ"),
                     l.t("The file is not one of the official images and may be corrupt or modified.",
                         "Файл не є одним з офіційних образів і може бути пошкодженим або зміненим.")),
                ] {
                    ui.checkbox(v, name);
                    ui.horizontal(|ui| { ui.add_space(26.0); ui.add(egui::Label::new(RichText::new(why).weak().small()).wrap()); });
                }
                ui.label(RichText::new(l.t("A model, major-version or hardware mismatch can never be overridden.", "Невідповідність моделі, старшої версії чи заліза обійти не можна.")).small());
            });
        });
    }

    fn notice(&self, ui: &mut egui::Ui) {
        let l = self.lang;
        let (fill, stroke) = notice_colors(ui);
        egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0, stroke)).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(bold(l.t("Before you start", "Перш ніж почати")));
            for t in [
                l.t("This tool has not been verified on a real device yet. Flash only a board you can afford to lose.",
                    "Цю програму ще не перевірено на реальному пристрої. Прошивайте лише плату, яку не шкода втратити."),
                l.t("The BMS does not protect the pack while it is in the bootloader.",
                    "Поки БМС у завантажувачі, вона не захищає батарею."),
                l.t("The update resets all settings. A backup is saved first.",
                    "Оновлення скидає всі налаштування. Спершу зберігається резервна копія."),
            ] {
                ui.horizontal_top(|ui| { ui.label("•"); ui.add(egui::Label::new(t).wrap()); });
            }
        });
        ui.add_space(10.0);
    }

    fn guide(&mut self, ui: &mut egui::Ui, cur: usize) {
        let (warn, steps) = i18n::guide(self.lang);
        let (fill, stroke) = notice_colors(ui);
        ui.add_space(6.0);
        egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0, stroke)).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(bold(warn)).wrap());
        });
        for (k, st) in steps.iter().enumerate() {
            let n = k + 1;
            ui.add_space(8.0);
            let hl = n == cur;
            let mut f = egui::Frame::new().corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8));
            if hl { f = f.fill(ACCENT.gamma_multiply(0.14)).stroke(egui::Stroke::new(1.5, ACCENT)) }
            let r = f.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 12.0, if hl { ACCENT } else { ui.visuals().widgets.inactive.bg_fill });
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::new(14.0, FontFamily::Name("bold".into())),
                        if hl { Color32::WHITE } else { ui.visuals().text_color() });
                    ui.add(egui::Label::new(bold(st.title).size(15.5)).wrap());
                });
                for b in st.body {
                    match b {
                        Block::Sub(t) => { ui.add_space(2.0); ui.label(bold(*t)); }
                        Block::Bullet(t) => { ui.horizontal_top(|ui| { ui.label("•"); ui.add(egui::Label::new(*t).wrap()); }); }
                    }
                }
            });
            if hl && self.guide_step != cur {
                self.guide_step = cur;
                r.response.scroll_to_me(Some(Align::Min));
            }
        }
        ui.add_space(8.0);
    }

    fn footer(&mut self, ui: &mut egui::Ui, run: &Run) {
        let l = self.lang;
        let busy = run.phase == Phase::Flashing;
        ui.add_space(8.0);
        if run.phase != Phase::Idle && run.n > 0 {
            let el = run.t0.map(|t0| run.t1.unwrap_or_else(Instant::now).duration_since(t0).as_secs()).unwrap_or(0);
            let text = if busy && run.sent == 0 { format!("{} {}", l.t("Waiting for the bootloader…", "Очікування завантажувача…"), mmss(el)) }
                else { format!("{} {} {} {} · {}", l.t("Block", "Блок"), run.sent, l.t("of", "з"), run.n, mmss(el)) };
            let mut pb = egui::ProgressBar::new(run.sent as f32 / run.n as f32).text(text).desired_height(24.0).corner_radius(4);
            if run.phase == Phase::Done { pb = pb.fill(ok_color(ui).gamma_multiply(0.6)) }
            else if !busy { pb = pb.fill(err_color(ui).gamma_multiply(0.6)) } else { pb = pb.fill(ACCENT) }
            ui.add(pb);
        }
        let blocker = self.blocker();
        ui.horizontal(|ui| {
            let btn_w = 120.0;
            ui.allocate_ui_with_layout(vec2(ui.available_width() - btn_w - 8.0, 0.0), Layout::top_down(Align::Min), |ui| {
                match run.phase {
                    Phase::Flashing => { ui.add(egui::Label::new(bold(l.t("Updating firmware… Do not disconnect the adapter or the BMS.", "Оновлення прошивки… Не від'єднуйте перетворювач і БМС."))).wrap()); }
                    Phase::Done => {
                        ui.label(bold(l.t("Update complete.", "Оновлення завершено.")).color(ok_color(ui)));
                        if let Some(v) = run.log.iter().rev().find_map(|x| x.split_once("verified: device now reports ").map(|(_, v)| v)) {
                            ui.label(format!("{} {v}", l.t("Verified: the device now reports", "Перевірено: пристрій тепер повідомляє")));
                        } else if run.log.iter().any(|x| x.contains("WARNING: device now reports") || x.contains("WARNING: no answer after the update")) {
                            ui.colored_label(err_color(ui), l.t("The new version could not be confirmed; see Details.", "Нову версію не вдалося підтвердити; див. «Подробиці»."));
                        }
                        ui.add(egui::Label::new(l.t("Restore your settings from the backup before reconnecting loads.", "Відновіть налаштування з резервної копії, перш ніж знову підключати навантаження.")).wrap());
                    }
                    Phase::Failed | Phase::Cancelled => {
                        let title = if run.phase == Phase::Failed { l.t("Update failed.", "Оновлення не вдалося.") } else { l.t("Update cancelled.", "Оновлення скасовано.") };
                        ui.label(bold(title).color(err_color(ui)));
                        match l.lead(&run.msg) {
                            Some(lead) => {
                                ui.add(egui::Label::new(lead).wrap());
                                ui.add(egui::Label::new(RichText::new(capitalized(&run.msg)).weak().small()).wrap());
                            }
                            None => { ui.add(egui::Label::new(capitalized(&run.msg)).wrap()); }
                        }
                    }
                    Phase::Idle => match &blocker {
                        Some(b) => { ui.label(RichText::new(b).weak()); }
                        None => { ui.label(l.t("Ready to flash.", "Усе готово до прошивки.")); }
                    },
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let size = [btn_w, 32.0];
                if busy {
                    if ui.add_sized(size, egui::Button::new(l.t("Cancel", "Скасувати"))).clicked() {
                        if run.sent == 0 { self.cancel.store(true, Ordering::SeqCst) } else { self.dialog = Some(Dialog::ConfirmCancel) }
                    }
                } else {
                    let enabled = blocker.is_none() && self.dialog.is_none();
                    let label = l.t("Flash", "Прошити");
                    let b = if enabled { egui::Button::new(bold(label).color(Color32::WHITE)).fill(ACCENT) } else { egui::Button::new(bold(label)) };
                    if ui.add_enabled_ui(enabled, |ui| ui.add_sized(size, b)).inner.clicked() { self.dialog = Some(Dialog::ConfirmFlash) }
                }
            });
        });
        // Where the files went: the worker announces them in its log.
        if run.phase != Phase::Idle {
            egui::Grid::new("paths").num_columns(2).spacing([8.0, 2.0]).show(ui, |ui| {
                for (prefix, name) in [("settings backup: ", l.t("Settings backup", "Резервна копія")), ("TX/RX log: ", l.t("Transfer log", "Журнал обміну"))] {
                    if let Some(p) = run.log.iter().rev().find_map(|x| x.split_once(prefix).map(|(_, p)| p)) {
                        ui.weak(name);
                        ui.add(egui::Label::new(p).selectable(true).truncate()).on_hover_text(p);
                        ui.end_row();
                    }
                }
            });
        }
        egui::CollapsingHeader::new(l.t("Details", "Подробиці")).id_salt("details").show_unindented(ui, |ui| {
            egui::ScrollArea::vertical().max_height(150.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                for x in &run.log { ui.add(egui::Label::new(RichText::new(x).monospace()).selectable(true)); }
                if run.log.is_empty() { ui.label(RichText::new(l.t("Nothing yet.", "Поки що порожньо.")).weak()); }
            });
        });
        ui.add_space(4.0);
    }

    fn dialogs(&mut self, ctx: &egui::Context, busy: bool, run_model: Option<(String, String)>) {
        let Some(d) = self.dialog else { return };
        if d != Dialog::ConfirmFlash && !busy { self.dialog = None; return } // the flash ended meanwhile
        let l = self.lang;
        let mut close = false;
        let resp = egui::Modal::new(egui::Id::unique("jkflash-dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            let (title, body, ok, ok_fill, cancel): (String, String, &str, Option<Color32>, Option<&str>) = match d {
                Dialog::ConfirmFlash => {
                    let (m, v) = run_model.clone().unwrap_or_default();
                    (format!("{} {m} V{v}?", l.t("Flash firmware", "Записати прошивку")),
                     format!("{} {}, {} {}.\n\n{}", l.t("Port", "Порт"), self.port, l.t("pack address", "адреса пакета"), self.slave,
                        l.t("The BMS will not protect the pack until the update finishes, and all settings will be reset. Do not disconnect the adapter or the BMS.",
                            "БМС не захищатиме батарею, доки оновлення не завершиться, а всі налаштування буде скинуто. Не від'єднуйте перетворювач і БМС.")),
                     l.t("Flash", "Прошити"), Some(ACCENT), Some(l.t("Cancel", "Скасувати")))
                }
                Dialog::ConfirmCancel => (l.t("Stop the update?", "Зупинити оновлення?").into(),
                    l.t("Blocks have already been written. Stopping now leaves the board without a complete application: it will stay in the bootloader until you flash it again (if it no longer answers, with the override 'The device does not answer').",
                        "Частину блоків уже записано. Якщо зупинити зараз, плата залишиться без повної програми і буде в завантажувачі, доки ви не прошиєте її знову (якщо вона не відповідає — з винятком «Пристрій не відповідає»).").into(),
                    l.t("Stop update", "Зупинити"), Some(DESTRUCTIVE), Some(l.t("Continue update", "Продовжити оновлення"))),
                Dialog::CloseBlocked => (l.t("An update is in progress", "Триває оновлення").into(),
                    l.t("Closing the window now would interrupt it and leave the board without a complete application. Wait until the update finishes.",
                        "Якщо закрити вікно зараз, оновлення перерветься і плата залишиться без повної програми. Дочекайтеся завершення оновлення.").into(),
                    "OK", None, None),
            };
            ui.label(RichText::new(title).heading());
            ui.add_space(4.0);
            ui.add(egui::Label::new(body).wrap());
            if d == Dialog::ConfirmFlash {
                if self.ov.no_answer {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(bold(l.t("\"The device does not answer\" is on: the model is not checked. Make sure the model sticker on the board matches the file.",
                        "Увімкнено «Пристрій не відповідає»: модель не перевіряється. Переконайтеся, що наліпка з моделлю на платі збігається з файлом."))).wrap());
                }
            }
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = match ok_fill { Some(c) => egui::Button::new(bold(ok).color(Color32::WHITE)).fill(c), None => egui::Button::new(ok) };
                if ui.add(b.min_size(vec2(96.0, 32.0))).clicked() {
                    close = true;
                    match d {
                        Dialog::ConfirmFlash => { self.dialog = None; self.start_flash(ctx) } // re-validates
                        Dialog::ConfirmCancel => self.cancel.store(true, Ordering::SeqCst),
                        Dialog::CloseBlocked => {}
                    }
                }
                if let Some(c) = cancel && ui.add(egui::Button::new(c).min_size(vec2(96.0, 32.0))).clicked() { close = true }
            });
        });
        if close || resp.should_close() { self.dialog = None }
    }
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        #[cfg(debug_assertions)]
        self.shots(ctx);
        if let Some(rx) = &self.probing
            && let Ok(r) = rx.try_recv() { self.dev = Some(r); self.probing = None; }
        let busy = self.run.lock().unwrap().phase == Phase::Flashing;
        if self.was_busy && !busy { self.dev = None; self.confirm.clear(); } // the board changed: read it again before another flash
        self.was_busy = busy;
        if busy {
            ctx.request_repaint_after(Duration::from_millis(250));
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::CloseBlocked);
            }
        }
        if !busy && self.dialog.is_none()
            && let Some(f) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            self.set_image(f.to_string_lossy().into_owned());
        }
        let run = {
            let r = self.run.lock().unwrap();
            Run { phase: r.phase, sent: r.sent, n: r.n, msg: r.msg.clone(), log: r.log.clone(), t0: r.t0, t1: r.t1 }
        };

        let cur = self.current_step(run.phase);
        // Too narrow for two columns: the guide collapses to its toggle in the top bar.
        let guide_fits = ctx.content_rect().width() >= 900.0;
        let guide = self.show_guide && guide_fits;
        egui::Panel::top("top").show(root, |ui| self.top_bar(ui, guide_fits));
        if guide {
            egui::Panel::right("guide").resizable(true).default_size(480.0).size_range(340.0..=760.0).show(root, |ui| {
                egui::ScrollArea::vertical().id_salt("guide-scroll").show(ui, |ui| self.guide(ui, cur));
            });
        }
        egui::Panel::bottom("footer").show(root, |ui| self.footer(ui, &run));
        egui::CentralPanel::default().show(root, |ui| {
            egui::ScrollArea::vertical().id_salt("form-scroll").show(ui, |ui| {
                ui.add_space(4.0);
                if !guide { self.notice(ui) } // the guide shows the same warnings
                ui.add_enabled_ui(!busy && self.dialog.is_none(), |ui| self.form(ui, ctx, cur));
            });
        });
        let model = match &self.img { Some(Ok(i)) => Some((i.model.clone(), i.version.clone())), _ => None };
        self.dialogs(ctx, busy, model);
    }
}

/// Debug builds only: `JKFLASH_SHOTS=<dir>` walks through UI states with a fake device and
/// fake progress, saves a PPM screenshot of each, then closes. Compiled out of release builds.
#[cfg(debug_assertions)]
impl App {
    fn shots(&mut self, ctx: &egui::Context) {
        let Some(dir) = std::env::var_os("JKFLASH_SHOTS") else { return };
        let img = std::env::var("JKFLASH_SHOTS_IMAGE").unwrap_or_default();
        const S: [&str; 12] = ["empty", "image", "device", "confirm", "flashing", "cancel", "done", "error", "light", "uk", "uk-error", "min"];
        let f = ctx.cumulative_frame_nr() as usize;
        let (k, t) = (f / 30, f % 30);
        ctx.request_repaint();
        if k >= S.len() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); return }
        let device_ready = |a: &mut App| {
            a.dev = Some(Ok(Some(Device { model: "JK-PB2A16S20P".into(), hw: "19A".into(), fw: "19.20".into() })));
            if let Some(Ok(i)) = &a.img { a.confirm = i.model.clone() }
            a.checklist = [true; 3];
        };
        if t == 0 {
            // JKFLASH_SHOTS_LANG=en|uk takes every state in one language (the user guide uses both).
            self.lang = match std::env::var("JKFLASH_SHOTS_LANG").as_deref() {
                Ok("uk") => Lang::Uk,
                Ok("en") => Lang::En,
                _ if S[k].starts_with("uk") => Lang::Uk,
                _ => Lang::En,
            };
            match S[k] {
                "empty" => self.ports.clear(),
                "image" => {
                    self.set_image(img);
                    self.ports = vec![
                        PortInfo { name: "/dev/ttyUSB0".into(), label: "USB 0403:6010 if0 Dual RS232-HS FT9XYZ".into(), adapter: true },
                        PortInfo { name: "/dev/ttyUSB1".into(), label: "USB 0403:6010 if1 Dual RS232-HS FT9XYZ".into(), adapter: false },
                    ];
                    self.port = "/dev/ttyUSB0".into();
                }
                "device" => device_ready(self),
                "confirm" => self.dialog = Some(Dialog::ConfirmFlash),
                "flashing" => {
                    self.dialog = None;
                    let n = match &self.img { Some(Ok(i)) => Xmodem::new(i.body()).n, _ => 804 };
                    let mut r = self.run.lock().unwrap();
                    r.phase = Phase::Flashing; r.sent = 312; r.n = n; r.t0 = Some(Instant::now() - Duration::from_secs(41));
                    r.log.push(format!("{}  device: model JK-PB2A16S20P  firmware 19.20", stamp()));
                    r.log.push(format!("{}  settings backup: {}.settings-1764590000.json", stamp(), self.path));
                    r.log.push(format!("{}  TX/RX log: {}.flash.log", stamp(), self.path));
                }
                "cancel" => self.dialog = Some(Dialog::ConfirmCancel),
                "done" => {
                    self.dialog = None;
                    let mut r = self.run.lock().unwrap();
                    r.phase = Phase::Done; r.sent = r.n; r.t1 = Some(Instant::now());
                    r.log.push(format!("{}  verified: device now reports JK-PB2A16S20P V19.36", stamp()));
                }
                "error" | "uk-error" => {
                    let mut r = self.run.lock().unwrap();
                    r.phase = Phase::Failed; r.sent = 312;
                    r.msg = "timeout after 312/804 blocks (10 s without a control byte). Do not power the board off. The board may be in the bootloader without a complete application: flash the same file again (if it no longer answers, with the 'device does not answer' override)".into();
                }
                "light" => {
                    { let mut r = self.run.lock().unwrap(); r.phase = Phase::Idle; r.n = 0; }
                    self.dev = Some(Ok(Some(Device { model: "JK-PB2A16S20P".into(), hw: "19A".into(), fw: "19.40".into() })));
                    ctx.set_theme(egui::Theme::Light);
                }
                "uk" => {
                    ctx.set_theme(egui::Theme::Dark);
                    { let mut r = self.run.lock().unwrap(); r.phase = Phase::Idle; r.n = 0; }
                    device_ready(self); self.checklist = [true, false, false];
                }
                "min" => {
                    { let mut r = self.run.lock().unwrap(); r.phase = Phase::Idle; r.n = 0; }
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(580.0, 520.0)));
                }
                _ => {}
            }
        }
        if t == 20 {
            let path = std::path::Path::new(&dir).join(format!("{}-{:02}-{}.ppm", std::env::var("JKFLASH_SHOTS_PREFIX").unwrap_or("shot".into()), k, S[k]));
            ctx.request_screenshot(move |im| {
                let mut b = format!("P6 {} {} 255\n", im.size[0], im.size[1]).into_bytes();
                for c in &im.pixels { b.extend_from_slice(&[c.r(), c.g(), c.b()]); }
                let _ = std::fs::write(path, b);
            });
        }
    }
}
