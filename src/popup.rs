//! Kısayolla açılan küçük arama penceresi. Ayrı süreçtir: iş bitince kapanır, böylece
//! arka planda (daemon) GUI belleği tutulmaz.
//!
//! Tasarım: koyu "orca" dünyası — siyah/beyaz zemin, tek okyanus-camgöbeği vurgusu.
//! Kodlar iri ve gruplu, her hesapta kalan süreyi gösteren akıcı bir halka var.

use crate::{autotype, importers, vault};
use eframe::egui::{
    self,
    ecolor::Hsva,
    text::{LayoutJob, TextWrapping},
    Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2,
};
use std::os::windows::process::CommandExt;
use std::{
    cell::RefCell,
    f32::consts::{FRAC_PI_2, TAU},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

// ---- Palet (koyu + açık) ----
struct Pal {
    bg: Color32,
    surface: Color32,
    surface_hi: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    hint: Color32,
    accent: Color32,
    accent_dim: Color32,
    amber: Color32,
    danger: Color32,
    on_accent: Color32,
}
const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
static DARK_PAL: Pal = Pal {
    bg: rgb(0x12, 0x14, 0x19),
    surface: rgb(0x1b, 0x1e, 0x26),
    surface_hi: rgb(0x23, 0x27, 0x32),
    border: rgb(0x2b, 0x30, 0x3c),
    text: rgb(0xec, 0xee, 0xf4),
    muted: rgb(0x8f, 0x97, 0xaa),
    hint: rgb(0x7d, 0x85, 0x98),
    accent: rgb(0x3f, 0xd0, 0xc9),
    accent_dim: rgb(0x1f, 0x6f, 0x73),
    amber: rgb(0xf5, 0xb5, 0x44),
    danger: rgb(0xf2, 0x66, 0x5c),
    on_accent: rgb(0x07, 0x24, 0x26),
};
// Açık tema: metin/vurgu renkleri beyaz üzerinde ≥4.5:1 kontrast için koyulaştırıldı.
static LIGHT_PAL: Pal = Pal {
    bg: rgb(0xf4, 0xf6, 0xf9),
    surface: rgb(0xff, 0xff, 0xff),
    surface_hi: rgb(0xe3, 0xf3, 0xf2),
    border: rgb(0xd5, 0xdb, 0xe5),
    text: rgb(0x14, 0x17, 0x1f),
    muted: rgb(0x55, 0x5e, 0x70),
    hint: rgb(0x5f, 0x68, 0x7a),
    accent: rgb(0x0b, 0x7c, 0x78),
    accent_dim: rgb(0x7a, 0xcb, 0xc7),
    amber: rgb(0xa8, 0x62, 0x00),
    danger: rgb(0xc8, 0x32, 0x28),
    on_accent: rgb(0xff, 0xff, 0xff),
};

thread_local! {
    static DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}
fn is_dark() -> bool {
    DARK.with(|d| d.get())
}
fn pal() -> &'static Pal {
    if is_dark() { &DARK_PAL } else { &LIGHT_PAL }
}

fn theme_file() -> std::path::PathBuf {
    vault::data_dir().join("theme")
}
/// Kayıtlı tercih (dark/light) yoksa Windows'un uygulama temasını izler.
fn detect_dark() -> bool {
    if let Ok(t) = std::fs::read_to_string(theme_file()) {
        match t.trim() {
            "dark" => return true,
            "light" => return false,
            _ => {}
        }
    }
    let out = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "/v", "AppsUseLightTheme"])
        .creation_flags(0x0800_0000)
        .output();
    match out {
        Ok(o) => !String::from_utf8_lossy(&o.stdout).contains("0x1"),
        Err(_) => true,
    }
}

// ---- Ölçüler ----
const W: f32 = 400.0;
const PAD: f32 = 12.0;
const ROW_H: f32 = 62.0;
const ROW_GAP: f32 = 4.0;
const MAX_ROWS: usize = 6;
const SEARCH_H: f32 = 40.0;
const STRIP_H: f32 = 22.0;
const FOOTER_H: f32 = 36.0;
const EMPTY_LIST_H: f32 = 200.0;
const EDIT_H: f32 = 280.0;
const UNLOCK_H: f32 = 126.0;

fn list_height(n: usize) -> f32 {
    if n == 0 {
        EMPTY_LIST_H
    } else {
        let rows = n.min(MAX_ROWS) as f32;
        rows * ROW_H + (rows - 1.0) * ROW_GAP
    }
}
fn window_height_with(list_h: f32) -> f32 {
    PAD + SEARCH_H + 6.0 + STRIP_H + 4.0 + list_h + 8.0 + FOOTER_H
}
fn window_height(n: usize) -> f32 {
    window_height_with(list_height(n))
}

enum Action {
    Type(String),
    Copy(String),
}

struct Done {
    account: usize,
    typed: bool,
    at: Instant,
}

struct App {
    accounts: Vec<vault::Account>,
    query: String,
    sel: usize,
    target: isize,
    target_title: String,
    title_l: String,
    status: Option<(String, Instant)>,
    done: Option<Done>,
    seen_focus: bool,
    first_frame: bool,
    out: Rc<RefCell<Option<Action>>>,
    unlock: Option<Unlock>,
    edit: Option<Edit>,
    /// (hesap indeksi, alan adı önerilsin mi) — ctx gerektiği için bir sonraki karede açılır.
    pending_edit: Option<(usize, bool)>,
    /// alan adı -> simge dokusu (None: henüz yok / indirilemedi)
    icons: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    icon_check: std::collections::HashMap<String, Instant>,
    icons_requested: bool,
}

#[derive(Default)]
struct Unlock {
    pass: String,
    error: String,
    first: bool,
}

struct Edit {
    idx: usize,
    issuer: String,
    name: String,
    domains: String,
    title: String,
    confirm_delete: bool,
    focus: Option<usize>,
    suggested: bool,
}

// ---------- Yazı tipleri ----------

fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

fn setup(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let load = |file: &str| std::fs::read(format!(r"C:\Windows\Fonts\{file}")).ok();
    let base = fonts.families[&FontFamily::Proportional].clone();
    let mut semi = base.clone();
    if let Some(b) = load("segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(egui::FontData::from_owned(b)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "segoe".into());
        semi.insert(0, "segoe".into());
    }
    if let Some(b) = load("seguisb.ttf") {
        fonts.font_data.insert("segoe-sb".into(), Arc::new(egui::FontData::from_owned(b)));
        semi.insert(0, "segoe-sb".into());
    }
    fonts.families.insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(fonts);
    apply_visuals(ctx);
}

/// egui'nin kendi çizdiği parçalar (seçim, imleç) aktif temaya uysun.
fn apply_visuals(ctx: &egui::Context) {
    let mut v = if is_dark() { egui::Visuals::dark() } else { egui::Visuals::light() };
    let a = pal().accent;
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), if is_dark() { 70 } else { 55 });
    v.selection.stroke = Stroke::new(1.0, a);
    v.text_cursor.stroke = Stroke::new(1.5, a);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = Color32::TRANSPARENT;
    ctx.set_visuals(v);
}

pub fn set_theme_pref(pref: &str) -> anyhow::Result<()> {
    anyhow::ensure!(matches!(pref, "dark" | "light" | "auto"), "dark, light veya auto olmalı");
    std::fs::write(theme_file(), pref)?;
    Ok(())
}

// ---------- Çizim yardımcıları ----------

fn hash(s: &str) -> u32 {
    s.to_lowercase().bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

fn badge_colors(key: &str) -> (Color32, Color32) {
    let h = (hash(key) % 360) as f32 / 360.0;
    if is_dark() {
        (Color32::from(Hsva::new(h, 0.50, 0.34, 1.0)), Color32::from(Hsva::new(h, 0.32, 0.97, 1.0)))
    } else {
        (Color32::from(Hsva::new(h, 0.20, 0.97, 1.0)), Color32::from(Hsva::new(h, 0.75, 0.42, 1.0)))
    }
}

fn lerp_col(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Kalan süreye göre renk: >11 sn camgöbeği, 10→6 sn amber, son 5 sn kırmızı (aralar yumuşak geçiş).
fn urgency(rem: f32) -> Color32 {
    if rem > 11.0 {
        pal().accent
    } else if rem > 10.0 {
        lerp_col(pal().amber, pal().accent, rem - 10.0)
    } else if rem > 6.0 {
        pal().amber
    } else if rem > 5.0 {
        lerp_col(pal().danger, pal().amber, rem - 5.0)
    } else {
        pal().danger
    }
}

fn trunc(p: &Painter, s: &str, f: FontId, c: Color32, w: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(s.to_string(), f, c);
    job.wrap = TextWrapping::truncate_at_width(w.max(8.0));
    p.layout_job(job)
}

fn text_left(p: &Painter, x: f32, cy: f32, s: &str, f: FontId, c: Color32) -> f32 {
    let g = p.layout_no_wrap(s.to_string(), f, c);
    let w = g.size().x;
    p.galley(Pos2::new(x, cy - g.size().y / 2.0), g, c);
    w
}

fn ring(p: &Painter, c: Pos2, r: f32, frac: f32, col: Color32) {
    p.circle_stroke(c, r, Stroke::new(3.0, pal().border));
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.001 {
        return;
    }
    let n = ((64.0 * frac).ceil() as usize).max(2);
    let at = |t: f32| {
        let a = -FRAC_PI_2 + TAU * frac * t;
        Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
    };
    let pts: Vec<Pos2> = (0..=n).map(|i| at(i as f32 / n as f32)).collect();
    p.add(Shape::line(pts, Stroke::new(3.0, col)));
    p.circle_filled(at(0.0), 1.5, col); // yuvarlak uçlar
    p.circle_filled(at(1.0), 1.5, col);
}

fn icon_search(p: &Painter, c: Pos2, col: Color32) {
    p.circle_stroke(Pos2::new(c.x - 1.5, c.y - 1.5), 5.5, Stroke::new(1.6, col));
    p.line_segment([Pos2::new(c.x + 2.6, c.y + 2.6), Pos2::new(c.x + 7.0, c.y + 7.0)], Stroke::new(1.8, col));
}
fn icon_plus(p: &Painter, c: Pos2, col: Color32) {
    p.line_segment([Pos2::new(c.x - 6.0, c.y), Pos2::new(c.x + 6.0, c.y)], Stroke::new(1.8, col));
    p.line_segment([Pos2::new(c.x, c.y - 6.0), Pos2::new(c.x, c.y + 6.0)], Stroke::new(1.8, col));
}
fn icon_check(p: &Painter, c: Pos2, col: Color32) {
    p.add(Shape::line(
        vec![Pos2::new(c.x - 6.0, c.y + 0.5), Pos2::new(c.x - 1.8, c.y + 4.8), Pos2::new(c.x + 6.5, c.y - 4.5)],
        Stroke::new(2.4, col),
    ));
}

fn icon_theme(p: &Painter, c: Pos2, col: Color32) {
    if is_dark() {
        // güneş (açık temaya geç)
        p.circle_stroke(c, 3.6, Stroke::new(1.6, col));
        for i in 0..8 {
            let a = i as f32 * TAU / 8.0;
            let (dx, dy) = (a.cos(), a.sin());
            p.line_segment([Pos2::new(c.x + dx * 6.2, c.y + dy * 6.2), Pos2::new(c.x + dx * 8.0, c.y + dy * 8.0)], Stroke::new(1.5, col));
        }
    } else {
        // ay (koyu temaya geç): dolu daire üzerinden zemin renginde kaydırılmış daire
        p.circle_filled(c, 6.5, col);
        p.circle_filled(Pos2::new(c.x + 3.4, c.y - 2.8), 5.6, pal().bg);
    }
}

fn keycap(p: &Painter, x: f32, cy: f32, key: &str, label: &str) -> f32 {
    let arrows = key == "↑↓";
    let g = p.layout_no_wrap(key.to_string(), font(11.0), pal().text);
    let w = if arrows { 26.0 } else { g.size().x + 12.0 };
    let r = Rect::from_min_size(Pos2::new(x, cy - 10.0), Vec2::new(w, 20.0));
    p.rect_filled(r, 5.0, pal().surface);
    p.rect_stroke(r, 5.0, Stroke::new(1.0, pal().border), StrokeKind::Inside);
    if arrows {
        let c = r.center();
        let tri = |cx: f32, up: bool| {
            let d = if up { -1.0 } else { 1.0 };
            p.add(Shape::convex_polygon(
                vec![Pos2::new(cx - 3.2, c.y - d * 1.6), Pos2::new(cx + 3.2, c.y - d * 1.6), Pos2::new(cx, c.y + d * 2.4)],
                pal().text,
                Stroke::NONE,
            ));
        };
        tri(c.x - 5.0, true);
        tri(c.x + 5.0, false);
    } else {
        p.galley(Pos2::new(r.left() + 6.0, cy - g.size().y / 2.0), g, pal().text);
    }
    let lw = text_left(p, r.right() + 6.0, cy, label, font(11.5), pal().hint);
    r.right() + 6.0 + lw + 14.0 - x
}

// ---------- Uygulama ----------

impl App {
    fn is_match(&self, a: &vault::Account) -> bool {
        if self.target == 0 {
            return false;
        }
        let needle = a.title_match.as_deref().filter(|s| !s.is_empty()).unwrap_or(&a.issuer).to_lowercase();
        !needle.is_empty() && self.title_l.contains(&needle)
    }

    /// Filtrelenmiş hesaplar; aktif pencereyle eşleşenler başta.
    fn visible(&self) -> Vec<usize> {
        let q = self.query.to_lowercase();
        let mut v: Vec<usize> = (0..self.accounts.len())
            .filter(|&i| {
                let a = &self.accounts[i];
                q.is_empty() || a.issuer.to_lowercase().contains(&q) || a.name.to_lowercase().contains(&q)
            })
            .collect();
        v.sort_by_key(|&i| !self.is_match(&self.accounts[i]));
        v
    }

    fn set_status(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), Instant::now()));
    }

    fn choose(&mut self, account: usize, copy: bool) {
        let Ok(code) = self.accounts[account].code() else { return };
        let typed = !copy && self.target != 0;
        *self.out.borrow_mut() = Some(if typed { Action::Type(code) } else { Action::Copy(code) });
        self.done = Some(Done { account, typed, at: Instant::now() });
    }

    fn add_from_clipboard(&mut self) {
        let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
        let mut rep = importers::Report::default();
        if importers::from_text(&text, &mut rep).is_err() || rep.accounts.is_empty() {
            return self.set_status("Panoda 2FA bağlantısı yok (otpauth://…)");
        }
        let mut added = 0;
        for a in rep.accounts {
            let dup = self.accounts.iter().any(|b| b.secret.eq_ignore_ascii_case(&a.secret) && b.issuer == a.issuer && b.name == a.name);
            if !dup {
                self.accounts.push(a);
                added += 1;
            }
        }
        match vault::save(&self.accounts) {
            Ok(()) => {
                if added == 1 {
                    // Tek hesap eklendiyse alan adı önerisiyle düzenleme ekranını aç.
                    self.pending_edit = Some((self.accounts.len() - 1, true));
                }
                self.set_status(if added == 0 { "Bu hesaplar zaten ekli".to_string() } else { format!("{added} hesap eklendi") })
            }
            Err(e) => self.set_status(format!("Kaydedilemedi: {e}")),
        }
    }

    fn empty_state(&mut self, ui: &mut egui::Ui, p: &Painter, rect: Rect, locked: bool) {
        let cx = rect.center().x;
        let mut y = rect.top() + 34.0;
        let g = p.layout_no_wrap("Henüz hesap yok".into(), semibold(18.0), pal().text);
        p.galley(Pos2::new(cx - g.size().x / 2.0, y), g.clone(), pal().text);
        y += g.size().y + 8.0;
        let g = p.layout(
            "2FA kurulum bağlantısını (otpauth://…) ya da Google Authenticator dışa aktarma bağlantısını kopyala, ardından panodan ekle.".into(),
            font(13.0),
            pal().muted,
            rect.width() - 56.0,
        );
        p.galley(Pos2::new(cx - g.size().x / 2.0, y), g.clone(), pal().muted);
        y += g.size().y + 18.0;
        let btn = Rect::from_center_size(Pos2::new(cx, y + 20.0), Vec2::new(170.0, 40.0));
        let r = ui.interact(btn, ui.scope_id().with("empty-add"), Sense::click());
        p.rect_filled(btn, 11.0, if r.hovered() { lerp_col(pal().accent, if is_dark() { Color32::WHITE } else { Color32::BLACK }, 0.15) } else { pal().accent });
        p.text(btn.center(), Align2::CENTER_CENTER, "Panodan ekle", semibold(14.0), pal().on_accent);
        if r.clicked() && !locked {
            self.add_from_clipboard();
        }
    }
}

impl App {
    /// Önbellekte hazır olan simgeleri doku olarak yükler; eksikler için bir kez indirme başlatır.
    fn load_icons(&mut self, ctx: &egui::Context, domains: &[String]) {
        if !self.icons_requested {
            self.icons_requested = true;
            crate::icons::request(domains.to_vec());
        }
        for d in domains {
            if matches!(self.icons.get(d), Some(Some(_))) {
                continue;
            }
            if self.icon_check.get(d).is_some_and(|t| t.elapsed() < Duration::from_millis(700)) {
                continue;
            }
            self.icon_check.insert(d.clone(), Instant::now());
            let Some(path) = crate::icons::png_path(d) else { continue };
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let Ok(img) = image::load_from_memory(&bytes) else { continue };
            let rgba = img.to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
            let tex = ctx.load_texture(format!("icon-{d}"), ci, egui::TextureOptions::LINEAR);
            self.icons.insert(d.clone(), Some(tex));
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(Duration::from_millis(33)); // akıcı halka

        // Odak kaybolunca kapan (menü gibi davransın).
        match ctx.input(|i| i.viewport().focused) {
            Some(true) => self.seen_focus = true,
            Some(false) if self.seen_focus => return ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
        // Geri bildirim bitince kapan.
        if let Some(d) = &self.done {
            if d.at.elapsed() >= Duration::from_millis(if d.typed { 380 } else { 800 }) {
                return ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.status.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(3)) {
            self.status = None;
        }

        if let Some((idx, suggest)) = self.pending_edit.take() {
            if idx < self.accounts.len() && self.done.is_none() {
                self.open_edit(&ctx, idx, suggest);
            }
        }
        if self.unlock.is_some() {
            return self.ui_unlock(ui, &ctx);
        }
        if self.edit.is_some() {
            return self.ui_edit(ui, &ctx);
        }

        let full = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(full.shrink(0.5),14.0, pal().bg);
        p.rect_stroke(full.shrink(0.5), 14.0, Stroke::new(1.0, pal().border), StrokeKind::Inside);

        let vis = self.visible();
        self.sel = self.sel.min(vis.len().saturating_sub(1));
        let locked = self.done.is_some();
        let (esc, up, down, enter, shift, ctrl_c, f2) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter),
                i.modifiers.shift,
                i.modifiers.ctrl && i.key_pressed(egui::Key::C) && self.query.is_empty(),
                i.key_pressed(egui::Key::F2),
            )
        });
        if esc {
            return ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if !locked {
            if up && self.sel > 0 {
                self.sel -= 1;
            }
            if down && self.sel + 1 < vis.len() {
                self.sel += 1;
            }
        }

        if f2 && !locked && !vis.is_empty() {
            self.pending_edit = Some((vis[self.sel], false));
        }

        let x0 = full.left() + PAD;
        let inner_w = W - 2.0 * PAD;
        let mut y = full.top() + PAD;

        // ---- Arama + ekle ----
        let add_rect = Rect::from_min_size(Pos2::new(x0 + inner_w - SEARCH_H, y), Vec2::splat(SEARCH_H));
        let search_rect = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(inner_w - SEARCH_H - 8.0, SEARCH_H));
        let te_rect = Rect::from_min_max(
            Pos2::new(search_rect.left() + 38.0, search_rect.top()),
            Pos2::new(search_rect.right() - 10.0, search_rect.bottom()),
        );
        // Önce arka plan, sonra üstüne metin kutusu.
        p.rect_filled(search_rect, 11.0, pal().surface);
        let te = ui.put(
            te_rect,
            egui::TextEdit::singleline(&mut self.query)
                .frame(egui::Frame::NONE)
                .font(font(14.5))
                .text_color(pal().text)
                .hint_text(egui::RichText::new("Hesap ara").font(font(14.5)).color(pal().muted))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(te_rect.width()),
        );
        if self.first_frame {
            te.request_focus();
            self.first_frame = false;
        }
        p.rect_stroke(search_rect, 11.0, Stroke::new(1.0, if te.has_focus() { pal().accent_dim } else { pal().border }), StrokeKind::Inside);
        icon_search(&p, Pos2::new(search_rect.left() + 19.0, search_rect.center().y), if te.has_focus() { pal().accent } else { pal().muted });

        let add = ui.interact(add_rect, ui.scope_id().with("add"), Sense::click()).on_hover_text("Panodan hesap ekle");
        p.rect_filled(add_rect, 11.0, if add.hovered() { pal().surface_hi } else { pal().surface });
        p.rect_stroke(add_rect, 11.0, Stroke::new(1.0, if add.hovered() { pal().accent_dim } else { pal().border }), StrokeKind::Inside);
        icon_plus(&p, add_rect.center(), if add.hovered() { pal().accent } else { pal().muted });
        if add.clicked() && !locked {
            self.add_from_clipboard();
        }
        y += SEARCH_H + 6.0;

        // ---- Hedef / durum satırı ----
        let strip = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(inner_w, STRIP_H));
        let drag = ui.interact(strip, ui.scope_id().with("drag"), Sense::drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let cy = strip.center().y;
        if let Some((msg, _)) = &self.status {
            p.circle_filled(Pos2::new(strip.left() + 6.0, cy), 3.0, pal().accent);
            let g = trunc(&p, msg, font(12.0), pal().accent, strip.width() - 20.0);
            p.galley(Pos2::new(strip.left() + 16.0, cy - g.size().y / 2.0), g, pal().accent);
        } else if self.target != 0 {
            p.circle_filled(Pos2::new(strip.left() + 6.0, cy), 3.0, pal().accent);
            let label = if self.target_title.is_empty() { "aktif pencere".to_string() } else { self.target_title.clone() };
            let w = text_left(&p, strip.left() + 16.0, cy, "Yazılacak yer:", font(12.0), pal().muted);
            let g = trunc(&p, &label, semibold(12.0), pal().text, strip.width() - 16.0 - w - 8.0);
            p.galley(Pos2::new(strip.left() + 16.0 + w + 6.0, cy - g.size().y / 2.0), g, pal().text);
        } else {
            p.circle_filled(Pos2::new(strip.left() + 6.0, cy), 3.0, pal().muted);
            text_left(&p, strip.left() + 16.0, cy, "Seçtiğin kod panoya kopyalanır", font(12.0), pal().muted);
        }
        y += STRIP_H + 4.0;

        // ---- Simgeler: indirilmiş olanları dokuya çevir, eksikleri arka planda iste ----
        let doms: Vec<String> = vis.iter().filter_map(|&i| self.accounts[i].icon_domain()).collect();
        self.load_icons(&ctx, &doms);

        // ---- Liste ----
        let list_h = list_height(self.accounts.len());
        let list_rect = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(inner_w, list_h));
        let now_f = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let now_s = now_f as u64;
        let moved = ctx.input(|i| i.pointer.delta() != Vec2::ZERO);
        let mut clicked: Option<usize> = None;
        let mut hovered_row: Option<usize> = None;
        let mut edit_req: Option<usize> = None;

        if self.accounts.is_empty() {
            self.empty_state(ui, &p, list_rect, locked);
        } else if vis.is_empty() {
            let c = list_rect.center();
            let g = trunc(&p, &format!("“{}” ile eşleşen hesap yok", self.query), font(13.5), pal().muted, inner_w - 24.0);
            p.galley(Pos2::new(c.x - g.size().x / 2.0, c.y - g.size().y / 2.0), g, pal().muted);
        } else {
            let (sel, done, target_typed) = (self.sel, self.done.as_ref().map(|d| d.account), self.done.as_ref().is_some_and(|d| d.typed));
            let accounts = &self.accounts;
            let icons = &self.icons;
            ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
                ui.spacing_mut().item_spacing.y = ROW_GAP;
                egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                    for (row, &i) in vis.iter().enumerate() {
                        let a = &accounts[i];
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(inner_w, ROW_H), Sense::click());
                        if resp.hovered() {
                            hovered_row = Some(row);
                        }
                        if resp.clicked() {
                            clicked = Some(row);
                        }
                        let selected = row == sel;
                        let finished = done == Some(i);
                        let p = ui.painter();

                        if selected || finished {
                            p.rect_filled(rect, 12.0, pal().surface_hi);
                            p.rect_stroke(rect, 12.0, Stroke::new(1.0, if finished { pal().accent } else { pal().accent_dim }), StrokeKind::Inside);
                        } else if resp.hovered() {
                            p.rect_filled(rect, 12.0, pal().surface);
                        }
                        let cy = rect.center().y;

                        // Rozet
                        let key = if a.issuer.is_empty() { &a.name } else { &a.issuer };
                        let (bg, fg) = badge_colors(key);
                        let badge = Rect::from_center_size(Pos2::new(rect.left() + 12.0 + 19.0, cy), Vec2::splat(38.0));
                        let icon = a.icon_domain().and_then(|d| icons.get(&d).cloned().flatten());
                        if let Some(tex) = icon {
                            // Açık zeminli kutu: koyu logolar (ör. GitHub) koyu temada da görünsün.
                            p.rect_filled(badge, 11.0, Color32::from_rgb(0xF3, 0xF5, 0xF9));
                            p.image(tex.id(), badge.shrink(8.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                        } else {
                            p.rect_filled(badge, 11.0, bg);
                            let letter = key.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or("?".into());
                            p.text(badge.center(), Align2::CENTER_CENTER, letter, semibold(17.0), fg);
                        }

                        // Sağ blok: halka (+ kod)
                        let period = a.period as f64;
                        let rem_f = (period - (now_f % period)) as f32;
                        let secs = rem_f.ceil() as u64;
                        let col = urgency(rem_f);
                        let rr = 15.0;
                        let ring_c = Pos2::new(rect.right() - 14.0 - rr, cy);
                        let text_x = badge.right() + 12.0;

                        if finished {
                            let msg = if target_typed { "Yazılıyor" } else { "Kopyalandı" };
                            let g = p.layout_no_wrap(msg.to_string(), semibold(14.0), pal().accent);
                            let right = rect.right() - 16.0;
                            icon_check(p, Pos2::new(right - g.size().x - 18.0, cy), pal().accent);
                            p.galley(Pos2::new(right - g.size().x, cy - g.size().y / 2.0), g, pal().accent);
                            let g = trunc(p, key, semibold(14.5), pal().text, 150.0);
                            p.galley(Pos2::new(text_x, cy - g.size().y / 2.0), g, pal().text);
                            continue;
                        }

                        let code = a.code_at(now_s).unwrap_or_else(|_| "------".into());
                        let mid = code.len() / 2;
                        let code_col = if rem_f <= 5.0 { pal().danger } else { pal().text };
                        let g1 = p.layout_no_wrap(code[..mid].to_string(), semibold(24.0), code_col);
                        let g2 = p.layout_no_wrap(code[mid..].to_string(), semibold(24.0), code_col);
                        let gap = 9.0;
                        let code_w = g1.size().x + gap + g2.size().x;
                        let code_x = ring_c.x - rr - 16.0 - code_w;
                        let (w1, h1, h2) = (g1.size().x, g1.size().y, g2.size().y);
                        p.galley(Pos2::new(code_x, cy - h1 / 2.0), g1, code_col);
                        p.galley(Pos2::new(code_x + w1 + gap, cy - h2 / 2.0), g2, code_col);

                        ring(p, ring_c, rr, rem_f / a.period as f32, col);
                        let sg = p.layout_no_wrap(secs.to_string(), semibold(11.0), col);
                        p.galley(ring_c - sg.size() / 2.0, sg, col);

                        // Düzenle (kalem): seçili/üstüne gelinen satırda
                        let show_pencil = selected || resp.hovered();
                        if show_pencil {
                            let pr = Rect::from_center_size(Pos2::new(code_x - 22.0, cy), Vec2::splat(28.0));
                            let r = ui.interact(pr, ui.scope_id().with(("edit-row", row)), Sense::click()).on_hover_text("Düzenle (F2)");
                            if r.hovered() {
                                p.rect_filled(pr, 8.0, pal().surface);
                            }
                            icon_pencil(p, pr.center(), if r.hovered() { pal().accent } else { pal().muted });
                            if r.clicked() {
                                edit_req = Some(i);
                            }
                        }

                        // Sol metin
                        let tw = code_x - text_x - 12.0 - if show_pencil { 34.0 } else { 0.0 };
                        let g = trunc(p, key, semibold(14.5), pal().text, tw);
                        let sub = if a.issuer.is_empty() { "" } else { a.name.as_str() };
                        if sub.is_empty() {
                            p.galley(Pos2::new(text_x, cy - g.size().y / 2.0), g, pal().text);
                        } else {
                            let g2 = trunc(p, sub, font(12.0), pal().muted, tw);
                            let total = g.size().y + 2.0 + g2.size().y;
                            let gh = g.size().y;
                            p.galley(Pos2::new(text_x, cy - total / 2.0), g, pal().text);
                            p.galley(Pos2::new(text_x, cy - total / 2.0 + gh + 2.0), g2, pal().muted);
                        }
                        if selected && (up || down) {
                            ui.scroll_to_rect(rect, None);
                        }
                    }
                });
            });
        }
        y += list_h + 8.0;

        if let Some(i) = edit_req {
            self.pending_edit = Some((i, false));
        }
        if moved && !locked {
            if let Some(r) = hovered_row {
                self.sel = r;
            }
        }

        // ---- Alt çubuk: klavye ipuçları ----
        let fy = y;
        p.line_segment([Pos2::new(full.left() + 1.0, fy), Pos2::new(full.right() - 1.0, fy)], Stroke::new(1.0, pal().border));
        let cy = fy + FOOTER_H / 2.0;
        let mut x = x0;
        x += keycap(&p, x, cy, "↑↓", "Seç");
        if self.target != 0 {
            x += keycap(&p, x, cy, "Enter", "Yaz");
            x += keycap(&p, x, cy, "Shift+Enter", "Kopyala");
        } else {
            x += keycap(&p, x, cy, "Enter", "Kopyala");
        }
        let esc_w = p.layout_no_wrap("Esc".into(), font(11.0), pal().text).size().x
            + 12.0
            + 6.0
            + p.layout_no_wrap("Kapat".into(), font(11.5), pal().hint).size().x;
        let esc_x = (full.right() - PAD - esc_w).max(x);
        keycap(&p, esc_x, cy, "Esc", "Kapat");
        let tb = Rect::from_center_size(Pos2::new(esc_x - 22.0, cy), Vec2::splat(26.0));
        let tr = ui
            .interact(tb, ui.scope_id().with("theme"), Sense::click())
            .on_hover_text(if is_dark() { "Açık tema" } else { "Koyu tema" });
        if tr.hovered() {
            p.rect_filled(tb, 7.0, pal().surface_hi);
        }
        icon_theme(&p, tb.center(), if tr.hovered() { pal().text } else { pal().muted });
        if tr.clicked() {
            let dark = !is_dark();
            DARK.with(|d| d.set(dark));
            let _ = set_theme_pref(if dark { "dark" } else { "light" });
            apply_visuals(&ctx);
        }

        // ---- Seçim ----
        if !locked {
            let pick = clicked.map(|r| (r, false)).or_else(|| {
                if (enter || ctrl_c) && !vis.is_empty() {
                    Some((self.sel, shift || ctrl_c))
                } else {
                    None
                }
            });
            if let Some((row, copy)) = pick {
                self.choose(vis[row], copy);
            }
        }
    }
}

fn icon_pencil(p: &Painter, c: Pos2, col: Color32) {
    p.line_segment([Pos2::new(c.x - 2.8, c.y + 2.8), Pos2::new(c.x + 4.6, c.y - 4.6)], Stroke::new(3.0, col));
    p.add(Shape::convex_polygon(
        vec![Pos2::new(c.x - 6.2, c.y + 6.2), Pos2::new(c.x - 5.6, c.y + 2.6), Pos2::new(c.x - 2.6, c.y + 5.6)],
        col,
        Stroke::NONE,
    ));
}

/// "https://www.GitHub.com/login, gist.github.com" → ["github.com", "gist.github.com"]
fn parse_domains(s: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for part in s.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let mut d = part.trim().to_lowercase();
        for pre in ["https://", "http://"] {
            if let Some(r) = d.strip_prefix(pre) {
                d = r.to_string();
            }
        }
        let host = d.split(['/', ':', '?', '#']).next().unwrap_or("");
        let host = host.trim_start_matches("www.").trim_matches('.').to_string();
        if !host.is_empty() && !out.contains(&host) {
            out.push(host);
        }
    }
    out
}

fn suggest_domain(issuer: &str) -> String {
    let s: String = issuer.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if s.is_empty() { String::new() } else { format!("{s}.com") }
}

fn form_field(ui: &mut egui::Ui, p: &Painter, x: f32, y: f32, w: f32, label: &str, text: &mut String, hint: &str, focus: bool, password: bool) -> egui::Response {
    text_left(p, x + 2.0, y + 7.0, label, font(11.5), pal().muted);
    let r = Rect::from_min_size(Pos2::new(x, y + 16.0), Vec2::new(w, 34.0));
    p.rect_filled(r, 10.0, pal().surface);
    let te = ui.put(
        r.shrink2(Vec2::new(11.0, 0.0)),
        egui::TextEdit::singleline(text)
            .password(password)
            .frame(egui::Frame::NONE)
            .font(font(13.5))
            .text_color(pal().text)
            .hint_text(egui::RichText::new(hint).font(font(13.5)).color(pal().hint))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(r.width() - 22.0),
    );
    if focus {
        te.request_focus();
    }
    p.rect_stroke(r, 10.0, Stroke::new(1.0, if te.has_focus() { pal().accent_dim } else { pal().border }), StrokeKind::Inside);
    te
}

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    Ghost,
    Primary,
    DangerOutline,
    DangerFilled,
}

fn button(ui: &mut egui::Ui, p: &Painter, rect: Rect, label: &str, kind: Btn) -> bool {
    let r = ui.interact(rect, ui.scope_id().with(("btn", label)), Sense::click());
    let (fill, stroke, txt) = match kind {
        Btn::Primary => (if r.hovered() { lerp_col(pal().accent, if is_dark() { Color32::WHITE } else { Color32::BLACK }, 0.15) } else { pal().accent }, Stroke::NONE, pal().on_accent),
        Btn::DangerFilled => (if r.hovered() { lerp_col(pal().danger, Color32::BLACK, 0.12) } else { pal().danger }, Stroke::NONE, Color32::WHITE),
        Btn::DangerOutline => (if r.hovered() { pal().surface } else { Color32::TRANSPARENT }, Stroke::new(1.0, pal().danger), pal().danger),
        Btn::Ghost => (if r.hovered() { pal().surface_hi } else { pal().surface }, Stroke::new(1.0, pal().border), pal().text),
    };
    p.rect_filled(rect, 10.0, fill);
    if stroke != Stroke::NONE {
        p.rect_stroke(rect, 10.0, stroke, StrokeKind::Inside);
    }
    p.text(rect.center(), Align2::CENTER_CENTER, label, semibold(13.5), txt);
    r.clicked()
}

impl App {
    fn open_edit(&mut self, ctx: &egui::Context, idx: usize, suggest: bool) {
        let a = &self.accounts[idx];
        let mut domains = a.domains.join(", ");
        let mut suggested = false;
        if domains.is_empty() && suggest {
            domains = suggest_domain(&a.issuer);
            suggested = !domains.is_empty();
        }
        self.edit = Some(Edit {
            idx,
            issuer: a.issuer.clone(),
            name: a.name.clone(),
            domains,
            title: a.title_match.clone().unwrap_or_default(),
            confirm_delete: false,
            focus: Some(if suggested { 2 } else { 0 }),
            suggested,
        });
        set_height(&ctx, window_height_with(EDIT_H));
    }

    fn ui_unlock(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let full = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(full.shrink(0.5), 14.0, pal().bg);
        p.rect_stroke(full.shrink(0.5), 14.0, Stroke::new(1.0, pal().border), StrokeKind::Inside);
        let Some(mut u) = self.unlock.take() else { return };
        let (esc, enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
        if esc {
            return ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let x0 = full.left() + PAD;
        let w = W - 2.0 * PAD;
        let mut y = full.top() + PAD;
        text_left(&p, x0 + 2.0, y + SEARCH_H / 2.0, "Kasa kilitli", semibold(17.0), pal().text);
        y += SEARCH_H + 6.0;
        let strip = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, STRIP_H));
        if ui.interact(strip, ui.scope_id().with("unlock-drag"), Sense::drag()).drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        text_left(&p, x0 + 2.0, strip.center().y, "Devam etmek için ana parolanı gir.", font(12.0), pal().muted);
        y += STRIP_H + 4.0;

        let first = std::mem::take(&mut u.first);
        let r = form_field(ui, &p, x0, y, w, "Ana parola", &mut u.pass, "••••••••", first, true);
        let submit_key = r.lost_focus() && enter;
        if !u.error.is_empty() {
            text_left(&p, x0 + 2.0, y + 60.0, &u.error, font(12.0), pal().danger);
        }
        let btn = Rect::from_min_size(Pos2::new(x0 + w - 120.0, y + 74.0), Vec2::new(120.0, 34.0));
        let go = button(ui, &p, btn, "Kilidi aç", Btn::Primary);

        let fy = full.top() + window_height_with(UNLOCK_H) - FOOTER_H;
        p.line_segment([Pos2::new(full.left() + 1.0, fy), Pos2::new(full.right() - 1.0, fy)], Stroke::new(1.0, pal().border));
        let cy = fy + FOOTER_H / 2.0;
        let x = x0 + keycap(&p, x0, cy, "Enter", "Aç");
        keycap(&p, x, cy, "Esc", "Kapat");

        if go || submit_key {
            match vault::unlock(&u.pass).and_then(|()| vault::load()) {
                Ok(accts) => {
                    self.accounts = accts;
                    self.set_status("Kilit açıldı");
                    set_height(&ctx, window_height(self.accounts.len()));
                    return;
                }
                Err(e) => {
                    u.error = e.to_string();
                    u.pass.clear();
                    u.first = true;
                }
            }
        }
        self.unlock = Some(u);
    }

    fn close_edit(&mut self, ctx: &egui::Context) {
        self.edit = None;
        set_height(&ctx, window_height(self.accounts.len()));
    }

    fn ui_edit(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let full = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(full.shrink(0.5), 14.0, pal().bg);
        p.rect_stroke(full.shrink(0.5), 14.0, Stroke::new(1.0, pal().border), StrokeKind::Inside);

        let Some(mut e) = self.edit.take() else { return };
        let (esc, enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
        let x0 = full.left() + PAD;
        let w = W - 2.0 * PAD;
        let mut y = full.top() + PAD;

        text_left(&p, x0 + 2.0, y + SEARCH_H / 2.0, "Hesabı düzenle", semibold(17.0), pal().text);
        y += SEARCH_H + 6.0;

        let strip = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, STRIP_H));
        if ui.interact(strip, ui.scope_id().with("edit-drag"), Sense::drag()).drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if let Some((m, _)) = &self.status {
            let g = trunc(&p, m, font(12.0), pal().accent, w - 4.0);
            p.galley(Pos2::new(strip.left() + 2.0, strip.center().y - g.size().y / 2.0), g, pal().accent);
        }
        y += STRIP_H + 4.0;

        let focus = e.focus.take();
        let mut submit = false;
        let r = form_field(ui, &p, x0, y, w, "Hizmet", &mut e.issuer, "ör. GitHub", focus == Some(0), false);
        submit |= r.lost_focus() && enter;
        let r = form_field(ui, &p, x0, y + 56.0, w, "Hesap", &mut e.name, "ör. ad@ornek.com", focus == Some(1), false);
        submit |= r.lost_focus() && enter;
        let r = form_field(ui, &p, x0, y + 112.0, w, "Alan adları (virgülle ayır)", &mut e.domains, "github.com, gist.github.com", focus == Some(2), false);
        submit |= r.lost_focus() && enter;
        let note = if e.suggested {
            "Öneri hazır: doğruysa Kaydet'e bas, değilse düzelt."
        } else {
            "Tarayıcı eklentisi bu hesabı yalnızca bu alan adlarında doldurur."
        };
        text_left(&p, x0 + 2.0, y + 164.0, note, font(11.5), if e.suggested { pal().accent } else { pal().hint });
        let r = form_field(ui, &p, x0, y + 182.0, w, "Pencere başlığı (masaüstü için, isteğe bağlı)", &mut e.title, "ör. GitHub Desktop", focus == Some(3), false);
        submit |= r.lost_focus() && enter;

        let by = y + 242.0;
        let del = button(
            ui,
            &p,
            Rect::from_min_size(Pos2::new(x0, by), Vec2::new(if e.confirm_delete { 104.0 } else { 76.0 }, 34.0)),
            if e.confirm_delete { "Evet, sil" } else { "Sil" },
            if e.confirm_delete { Btn::DangerFilled } else { Btn::DangerOutline },
        );
        let save_r = Rect::from_min_size(Pos2::new(x0 + w - 104.0, by), Vec2::new(104.0, 34.0));
        let save = button(ui, &p, save_r, "Kaydet", Btn::Primary);
        let cancel = button(ui, &p, Rect::from_min_size(Pos2::new(save_r.left() - 8.0 - 88.0, by), Vec2::new(88.0, 34.0)), "Vazgeç", Btn::Ghost);

        // Alt çubuk
        let fy = full.top() + window_height_with(EDIT_H) - FOOTER_H;
        p.line_segment([Pos2::new(full.left() + 1.0, fy), Pos2::new(full.right() - 1.0, fy)], Stroke::new(1.0, pal().border));
        let cy = fy + FOOTER_H / 2.0;
        let x = x0 + keycap(&p, x0, cy, "Enter", "Kaydet");
        keycap(&p, x, cy, "Esc", "Vazgeç");

        if esc || cancel {
            return self.close_edit(ctx);
        }
        if del {
            if e.confirm_delete {
                self.accounts.remove(e.idx);
                let msg = match vault::save(&self.accounts) {
                    Ok(()) => "Hesap silindi".to_string(),
                    Err(err) => format!("Silme kaydedilemedi: {err}"),
                };
                self.sel = 0;
                self.set_status(msg);
                return self.close_edit(ctx);
            }
            e.confirm_delete = true;
            self.set_status("Silmek için tekrar tıkla — geri alınamaz");
        }
        if save || submit {
            let (issuer, name) = (e.issuer.trim().to_string(), e.name.trim().to_string());
            if issuer.is_empty() && name.is_empty() {
                self.set_status("Hizmet veya hesap adı gerekli");
            } else {
                let a = &mut self.accounts[e.idx];
                a.issuer = issuer;
                a.name = name;
                a.domains = parse_domains(&e.domains);
                a.title_match = Some(e.title.trim().to_string()).filter(|s| !s.is_empty());
                match vault::save(&self.accounts) {
                    Ok(()) => {
                        self.set_status("Kaydedildi");
                        return self.close_edit(ctx);
                    }
                    Err(err) => self.set_status(format!("Kaydedilemedi: {err}")),
                }
            }
        }
        self.edit = Some(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_normalized() {
        assert_eq!(parse_domains("https://www.GitHub.com/login, gist.github.com;github.com"), vec!["github.com", "gist.github.com"]);
        assert_eq!(parse_domains("  "), Vec::<String>::new());
        assert_eq!(parse_domains("localhost:8443"), vec!["localhost"]);
    }

    #[test]
    fn domain_suggestion() {
        assert_eq!(suggest_domain("GitHub"), "github.com");
        assert_eq!(suggest_domain("Microsoft Entra ID"), "microsoftentraid.com");
        assert_eq!(suggest_domain("🔒"), "");
    }
}

/// Çalışma alanının (görev çubuğu hariç) sağ alt köşesi: sistem tepsisinin hemen üstü.
fn anchor_pos(h: f32) -> Pos2 {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    const MARGIN: f32 = 12.0;
    unsafe {
        // Piksel koordinatları için süreç DPI farkında olmalı (winit de aynısını ister; tekrar çağrı zararsız).
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut r = RECT::default();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_err() {
            return Pos2::new(100.0, 100.0);
        }
        let scale = (GetDpiForSystem() as f32 / 96.0).max(0.5);
        Pos2::new((r.right as f32 / scale - W - MARGIN).max(0.0), (r.bottom as f32 / scale - h - MARGIN).max(0.0))
    }
}

/// Boyut değişince alt kenarı sabit tutar (pencere tepsiden yukarı doğru büyür).
fn set_height(ctx: &egui::Context, h: f32) {
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(W, h)));
    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(anchor_pos(h)));
}

pub fn run(target: isize) -> anyhow::Result<()> {
    let locked = vault::is_locked();
    let accounts = if locked { vec![] } else { vault::load()? };
    let out = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let height = if locked { window_height_with(UNLOCK_H) } else { window_height(accounts.len()) };
    DARK.with(|d| d.set(detect_dark()));
    let target_title = if target != 0 { autotype::title_of(target) } else { String::new() };
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([W, height])
            .with_position(anchor_pos(height))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top(),
        ..Default::default()
    };
    eframe::run_native(
        "orca2fa",
        opts,
        Box::new(move |cc| {
            setup(&cc.egui_ctx);
            let title_l = target_title.to_lowercase();
            let app = App {
                accounts,
                query: String::new(),
                sel: 0,
                target,
                target_title,
                title_l,
                status: None,
                done: None,
                seen_focus: false,
                first_frame: true,
                out: out2,
                unlock: if locked { Some(Unlock { first: true, ..Default::default() }) } else { None },
                edit: None,
                pending_edit: None,
                icons: Default::default(),
                icon_check: Default::default(),
                icons_requested: false,
            };
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("popup hatası: {e}"))?;

    // Pencere kapandıktan sonra: hedefe odak ver ve yaz / panoya kopyala.
    let action = out.borrow_mut().take();
    match action {
        Some(Action::Type(code)) => {
            autotype::focus(target);
            std::thread::sleep(Duration::from_millis(120));
            autotype::type_text(&code)?;
        }
        Some(Action::Copy(code)) => {
            use arboard::SetExtWindows;
            // Win+V geçmişine ve bulut panosuna düşmesin.
            arboard::Clipboard::new()?
                .set()
                .exclude_from_monitoring()
                .exclude_from_cloud()
                .exclude_from_history()
                .text(code)?;
            crate::daemon::spawn_clip_clear();
        }
        None => {}
    }
    Ok(())
}

/// Panodaki değer hâlâ kopyaladığımız koddan ibaretse 30 sn sonra temizler.
pub fn clip_clear() -> anyhow::Result<()> {
    let mut cb = arboard::Clipboard::new()?;
    let before = cb.get_text().unwrap_or_default();
    std::thread::sleep(Duration::from_secs(30));
    if !before.is_empty() && cb.get_text().unwrap_or_default() == before {
        cb.clear()?;
    }
    Ok(())
}
