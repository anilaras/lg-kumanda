//! LG Kumanda — LG NetCast (2012-2013) Smart TV'ler için tek pencereli
//! kumanda ve canlı yayın izleyici.

mod audio;
mod discovery;
mod roap;
mod stream;

use eframe::egui::{self, Color32, RichText, Vec2};
use roap::{Item, LgTv};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use stream::StreamShared;

// ---------------------------------------------------------------------------
// Ayarlar
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default, Clone)]
struct Config {
    ip: Option<String>,
    pairing_key: Option<String>,
    stream_source: Option<i32>,
}

fn config_path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| ".".into()).join("lg-kumanda").join("config.json")
}

fn load_config() -> Config {
    std::fs::read_to_string(config_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_config(c: &Config) {
    let p = config_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, serde_json::to_string_pretty(c).unwrap_or_default());
}

// ---------------------------------------------------------------------------
// Arka plan işçisi: TV ile tüm ağ işleri burada (arayüz donmasın)
// ---------------------------------------------------------------------------

enum Job {
    Discover,
    ShowKey(String),
    Pair(String, String),
    Key(String),
    TouchMove(i32, i32),
    TouchClick,
    Wheel(bool),
    Cursor,
    Text(String),
    LoadChannels,
    Channel(Item),
    Refresh,
}

#[derive(Default)]
struct Shared {
    status: String,
    devices: Vec<discovery::Device>,
    channels: Vec<Item>,
    channel_name: String,
    tv: Option<LgTv>,
    paired: bool,
    busy: bool,
    pair_prompt: bool,
}

fn worker(rx: std::sync::mpsc::Receiver<Job>, shared: Arc<Mutex<Shared>>, ctx: egui::Context, mut cfg: Config) {
    let set_status = |s: String| {
        shared.lock().unwrap().status = s;
        ctx.request_repaint();
    };
    while let Ok(job) = rx.recv() {
        let tv = shared.lock().unwrap().tv.clone();
        // Arka plandaki periyodik sorgu: hata olursa durum çubuğunu kirletme
        let is_refresh = matches!(job, Job::Refresh);
        shared.lock().unwrap().busy = !is_refresh;
        let res: Result<(), String> = (|| {
            match job {
                Job::Discover => {
                    set_status("TV aranıyor…".into());
                    let devs = discovery::discover(Duration::from_secs(3));
                    let n = devs.len();
                    let mut s = shared.lock().unwrap();
                    s.devices = devs;
                    s.status = if n == 0 { "TV bulunamadı. IP adresini elle girin.".into() } else { format!("{n} TV bulundu") };
                }
                Job::ShowKey(ip) => {
                    let tv = LgTv::new(&ip, None);
                    tv.request_pairing_key().map_err(|e| e.to_string())?;
                    let mut s = shared.lock().unwrap();
                    s.tv = Some(tv);
                    s.pair_prompt = true;
                    s.status = "TV ekranındaki eşleştirme anahtarını girin".into();
                }
                Job::Pair(ip, key) => {
                    let tv = match tv.filter(|t| t.ip == ip) {
                        Some(t) => t,
                        None => LgTv::new(&ip, None),
                    };
                    tv.pair(Some(&key)).map_err(|e| e.to_string())?;
                    cfg.ip = Some(ip);
                    cfg.pairing_key = tv.pairing_key();
                    save_config(&cfg);
                    let mut s = shared.lock().unwrap();
                    s.tv = Some(tv);
                    s.paired = true;
                    s.pair_prompt = false;
                    s.status = "✓ Eşleştirildi".into();
                }
                other => {
                    let tv = tv.ok_or("Önce bir TV ile eşleştirin")?;
                    let e = |r: roap::Result<()>| r.map_err(|e| e.to_string());
                    match other {
                        Job::Key(k) => e(tv.key(&k))?,
                        Job::TouchMove(x, y) => e(tv.touch_move(x, y))?,
                        Job::TouchClick => e(tv.touch_click())?,
                        Job::Wheel(up) => e(tv.touch_wheel(up))?,
                        Job::Cursor => e(tv.cursor_visible(true))?,
                        Job::Text(t) => e(tv.text(&t, true))?,
                        Job::LoadChannels => {
                            let list = tv.data_items("channel_list").map_err(|e| e.to_string())?;
                            let n = list.len();
                            let mut s = shared.lock().unwrap();
                            s.channels = list;
                            s.status = format!("{n} kanal yüklendi");
                        }
                        Job::Channel(ch) => e(tv.change_channel(&ch))?,
                        Job::Refresh => {
                            let ch = tv.current_channel().map_err(|e| e.to_string())?;
                            let name = ["chname", "progName", "title"].iter().find_map(|k| ch.get(*k).filter(|v| !v.is_empty()).cloned()).unwrap_or_default();
                            let num = ch.get("major").cloned().unwrap_or_default();
                            shared.lock().unwrap().channel_name = format!("{num} {name}").trim().to_string();
                        }
                        _ => {}
                    }
                }
            }
            Ok(())
        })();
        let mut s = shared.lock().unwrap();
        s.busy = false;
        if let (Err(e), false) = (res, is_refresh) {
            s.status = format!("⚠ {e}");
        }
        drop(s);
        ctx.request_repaint();
    }
}

// ---------------------------------------------------------------------------
// Arayüz
// ---------------------------------------------------------------------------

struct LgApp {
    shared: Arc<Mutex<Shared>>,
    jobs: Sender<Job>,
    cfg: Config,
    ip_input: String,
    key_input: String,
    text_input: String,
    stream: Option<(Arc<StreamShared>, std::thread::JoinHandle<()>)>,
    texture: Option<egui::TextureHandle>,
    last_seq: u64,
    touch_acc: Vec2,
    last_touch: Instant,
    last_refresh: Instant,
    fullscreen: bool,
    volume: f32,
    show_channels: bool,
}

impl LgApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = load_config();
        let shared = Arc::new(Mutex::new(Shared::default()));
        if let (Some(ip), Some(key)) = (&cfg.ip, &cfg.pairing_key) {
            let mut s = shared.lock().unwrap();
            s.tv = Some(LgTv::new(ip, Some(key.clone())));
            s.paired = true;
            s.status = format!("TV: {ip}");
        } else {
            shared.lock().unwrap().status = "TV ile eşleştirilmedi".into();
        }
        let (tx, rx) = channel();
        {
            let (sh, ctx, c) = (shared.clone(), cc.egui_ctx.clone(), cfg.clone());
            std::thread::spawn(move || worker(rx, sh, ctx, c));
        }
        if cfg.pairing_key.is_none() {
            let _ = tx.send(Job::Discover);
        } else {
            let _ = tx.send(Job::Refresh);
        }
        // Kumanda simgeleri (▲▼⏻⏪⏸⏩) için gömülü yazı tipi — sisteme bağımlı değil
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "symbols".into(),
            Arc::new(egui::FontData::from_static(include_bytes!("../assets/NotoSansSymbols2-Regular.ttf"))),
        );
        for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(fam).or_default().push("symbols".into());
        }
        cc.egui_ctx.set_fonts(fonts);

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(24, 26, 32);
        cc.egui_ctx.set_visuals(visuals);
        LgApp {
            shared,
            jobs: tx,
            ip_input: cfg.ip.clone().unwrap_or_default(),
            cfg,
            key_input: String::new(),
            text_input: String::new(),
            stream: None,
            texture: None,
            last_seq: u64::MAX,
            touch_acc: Vec2::ZERO,
            last_touch: Instant::now(),
            last_refresh: Instant::now(),
            fullscreen: false,
            volume: 1.0,
            show_channels: false,
        }
    }

    fn send(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    fn streaming(&self) -> bool {
        self.stream.as_ref().map(|(s, _)| s.running.load(Ordering::Relaxed)).unwrap_or(false)
    }

    fn start_stream(&mut self, ctx: &egui::Context) {
        if self.streaming() {
            return;
        }
        let Some(tv) = self.shared.lock().unwrap().tv.clone() else {
            self.shared.lock().unwrap().status = "⚠ Önce TV ile eşleştirin".into();
            return;
        };
        let sh = StreamShared::new();
        sh.set_volume(self.volume);
        let c = ctx.clone();
        let h = stream::start(tv, self.cfg.stream_source, sh.clone(), Arc::new(move || c.request_repaint()));
        self.stream = Some((sh, h));
    }

    fn stop_stream(&mut self) {
        if let Some((sh, _)) = &self.stream {
            sh.stop.store(true, Ordering::Relaxed);
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        use egui::Key::*;
        let map = [
            (ArrowUp, "UP"), (ArrowDown, "DOWN"), (ArrowLeft, "LEFT"), (ArrowRight, "RIGHT"),
            (Enter, "OK"), (Backspace, "BACK"), (Escape, "EXIT"), (Plus, "VOL_UP"), (Equals, "VOL_UP"),
            (Minus, "VOL_DOWN"), (M, "MUTE"), (PageUp, "CH_UP"), (PageDown, "CH_DOWN"), (H, "HOME"),
            (Num0, "0"), (Num1, "1"), (Num2, "2"), (Num3, "3"), (Num4, "4"),
            (Num5, "5"), (Num6, "6"), (Num7, "7"), (Num8, "8"), (Num9, "9"),
        ];
        let (keys, fs) = ctx.input(|i| {
            let keys: Vec<&str> = map.iter().filter(|(k, _)| i.key_pressed(*k)).map(|(_, n)| *n).collect();
            (keys, i.key_pressed(F11) || i.key_pressed(F))
        });
        // Tam ekranda Esc: tam ekrandan çık
        for k in keys {
            if k == "EXIT" && self.fullscreen {
                self.set_fullscreen(ctx, false);
                continue;
            }
            self.send(Job::Key(k.into()));
        }
        if fs {
            self.set_fullscreen(ctx, !self.fullscreen);
        }
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    fn connection_bar(&mut self, ctx: &egui::Context) {
        let (status, paired, devices, prompt, busy, chname) = {
            let s = self.shared.lock().unwrap();
            (s.status.clone(), s.paired, s.devices.clone(), s.pair_prompt, s.busy, s.channel_name.clone())
        };
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("📺 LG Kumanda").size(18.0).strong());
                ui.separator();
                if busy {
                    ui.spinner();
                }
                ui.label(&status);
                if !chname.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(&chname).color(Color32::LIGHT_BLUE));
                }
            });
            if !paired || prompt {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("TV IP:");
                    ui.add(egui::TextEdit::singleline(&mut self.ip_input).desired_width(130.0));
                    if ui.button("🔍 Ara").clicked() {
                        self.send(Job::Discover);
                    }
                    for d in &devices {
                        if ui.button(format!("{} ({})", d.ip, d.model)).on_hover_text(&d.mac).clicked() {
                            self.ip_input = d.ip.clone();
                        }
                    }
                    ui.separator();
                    if ui.button("TV'de anahtarı göster").clicked() && !self.ip_input.trim().is_empty() {
                        self.send(Job::ShowKey(self.ip_input.trim().to_string()));
                    }
                    ui.label("Anahtar:");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.key_input).desired_width(80.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.button("Eşleştir").clicked() || enter) && !self.key_input.trim().is_empty() {
                        self.send(Job::Pair(self.ip_input.trim().to_string(), self.key_input.trim().to_string()));
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.small(format!("Bağlı TV: {}", self.cfg.ip.clone().unwrap_or_else(|| self.ip_input.clone())));
                    if ui.small_button("TV değiştir / yeniden eşleştir").clicked() {
                        let mut s = self.shared.lock().unwrap();
                        s.paired = false;
                        s.pair_prompt = true;
                    }
                });
            }
            ui.add_space(4.0);
        });
    }

    fn remote_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("remote").resizable(false).exact_width(300.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                let tx = self.jobs.clone();
                let full = Vec2::new(86.0, 34.0);
                let kb = |ui: &mut egui::Ui, label: &str, key: &str, size: Vec2, fill: Option<Color32>| {
                    let mut b = egui::Button::new(RichText::new(label).size(15.0)).min_size(size);
                    if let Some(f) = fill {
                        b = b.fill(f);
                    }
                    if ui.add(b).clicked() {
                        let _ = tx.send(Job::Key(key.into()));
                    }
                };

                ui.horizontal(|ui| {
                    kb(ui, "⏻ Kapat", "POWER", full, Some(Color32::from_rgb(170, 20, 40)));
                    kb(ui, "Kaynak", "INPUT", full, None);
                    kb(ui, "Home", "HOME", full, None);
                });
                ui.horizontal(|ui| {
                    kb(ui, "Menü", "MENU", full, None);
                    kb(ui, "Q.Menü", "QMENU", full, None);
                    kb(ui, "Bilgi", "INFO", full, None);
                });
                ui.add_space(8.0);

                // Yön tuşları
                let d = Vec2::new(64.0, 48.0);
                egui::Grid::new("dpad").spacing([6.0, 6.0]).show(ui, |ui| {
                    ui.label("");
                    kb(ui, "▲", "UP", d, None);
                    ui.label("");
                    ui.end_row();
                    kb(ui, "◀", "LEFT", d, None);
                    kb(ui, "OK", "OK", d, Some(Color32::from_rgb(60, 66, 82)));
                    kb(ui, "▶", "RIGHT", d, None);
                    ui.end_row();
                    ui.label("");
                    kb(ui, "▼", "DOWN", d, None);
                    ui.label("");
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    kb(ui, "↩ Geri", "BACK", Vec2::new(132.0, 34.0), None);
                    kb(ui, "Çıkış", "EXIT", Vec2::new(132.0, 34.0), None);
                });
                ui.add_space(8.0);

                let s = Vec2::new(64.0, 34.0);
                egui::Grid::new("volch").spacing([6.0, 6.0]).show(ui, |ui| {
                    kb(ui, "Ses +", "VOL_UP", s, None);
                    kb(ui, "Sessiz", "MUTE", s, None);
                    kb(ui, "Kanal +", "CH_UP", s, None);
                    kb(ui, "Q.View", "PREV_CH", s, None);
                    ui.end_row();
                    kb(ui, "Ses −", "VOL_DOWN", s, None);
                    kb(ui, "Uyg.", "APPS", s, None);
                    kb(ui, "Kanal −", "CH_DOWN", s, None);
                    kb(ui, "Rehber", "GUIDE", s, None);
                    ui.end_row();
                });
                ui.add_space(8.0);

                let n = Vec2::new(86.0, 32.0);
                egui::Grid::new("num").spacing([6.0, 6.0]).show(ui, |ui| {
                    for row in [["1", "2", "3"], ["4", "5", "6"], ["7", "8", "9"]] {
                        for k in row {
                            kb(ui, k, k, n, None);
                        }
                        ui.end_row();
                    }
                    kb(ui, "-", "DASH", n, None);
                    kb(ui, "0", "0", n, None);
                    kb(ui, "Liste", "CH_LIST", n, None);
                    ui.end_row();
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let c = Vec2::new(64.0, 26.0);
                    kb(ui, "", "RED", c, Some(Color32::from_rgb(180, 38, 30)));
                    kb(ui, "", "GREEN", c, Some(Color32::from_rgb(30, 125, 50)));
                    kb(ui, "", "YELLOW", c, Some(Color32::from_rgb(166, 138, 0)));
                    kb(ui, "", "BLUE", c, Some(Color32::from_rgb(29, 79, 168)));
                });
                ui.horizontal(|ui| {
                    let c = Vec2::new(64.0, 30.0);
                    kb(ui, "⏪", "REW", c, None);
                    kb(ui, "▶", "PLAY", c, None);
                    kb(ui, "⏸", "PAUSE", c, None);
                    kb(ui, "⏩", "FF", c, None);
                });
                ui.add_space(10.0);

                // Fare alanı
                ui.label(RichText::new("Fare alanı").small().weak());
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(282.0, 120.0), egui::Sense::click_and_drag());
                ui.painter().rect_filled(rect, 8.0, Color32::from_rgb(16, 18, 22));
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "sürükle: imleç · tıkla: seç · tekerlek: kaydır",
                    egui::FontId::proportional(11.0),
                    Color32::GRAY,
                );
                if resp.drag_started() {
                    self.send(Job::Cursor);
                }
                if resp.dragged() {
                    self.touch_acc += resp.drag_delta() * 1.5;
                }
                if resp.clicked() {
                    self.send(Job::TouchClick);
                }
                if resp.hovered() {
                    let sc = ui.input(|i| i.raw_scroll_delta.y);
                    if sc.abs() > 0.5 {
                        self.send(Job::Wheel(sc > 0.0));
                    }
                }
                if self.touch_acc.length() >= 1.0 && self.last_touch.elapsed() > Duration::from_millis(50) {
                    let (x, y) = (self.touch_acc.x.round() as i32, self.touch_acc.y.round() as i32);
                    self.touch_acc = Vec2::ZERO;
                    self.last_touch = Instant::now();
                    self.send(Job::TouchMove(x, y));
                }
                if resp.dragged() {
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                }
                ui.add_space(8.0);

                // Yazı
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.text_input).hint_text("TV'ye yazı gönder").desired_width(200.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Gönder").clicked() || enter {
                        self.send(Job::Text(self.text_input.clone()));
                    }
                });
                ui.add_space(8.0);

                // Kanal listesi
                ui.horizontal(|ui| {
                    if ui.button("Kanal listesi").clicked() {
                        self.show_channels = !self.show_channels;
                        if self.show_channels {
                            self.send(Job::LoadChannels);
                        }
                    }
                });
                if self.show_channels {
                    let channels = self.shared.lock().unwrap().channels.clone();
                    for ch in channels {
                        let num = ch.get("major").cloned().unwrap_or_default();
                        let minor = ch.get("minor").filter(|m| !m.is_empty() && m.as_str() != "0").map(|m| format!("-{m}")).unwrap_or_default();
                        let name = ch.get("chname").or(ch.get("name")).cloned().unwrap_or_default();
                        if ui.add(egui::Button::new(format!("{num}{minor}  {name}")).min_size(Vec2::new(282.0, 24.0))).clicked() {
                            self.send(Job::Channel(ch.clone()));
                        }
                    }
                }
                ui.add_space(10.0);
                ui.label(RichText::new("Klavye: oklar, Enter=OK, Backspace=Geri, +/− ses, M sessiz, PgUp/PgDn kanal, H home, 0-9, F tam ekran").small().weak());
            });
        });
    }

    fn video_area(&mut self, ctx: &egui::Context) {
        // Yeni kare geldiyse dokuyu güncelle
        if let Some((sh, _)) = &self.stream {
            let seq = sh.frame_seq.load(Ordering::Relaxed);
            if seq != self.last_seq {
                self.last_seq = seq;
                match sh.frame.lock().unwrap().as_ref() {
                    Some(f) => {
                        let img = egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.rgba);
                        match &mut self.texture {
                            Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                            None => self.texture = Some(ctx.load_texture("tv", img, egui::TextureOptions::LINEAR)),
                        }
                    }
                    None => self.texture = None,
                }
            }
        }
        let streaming = self.streaming();
        let stream_status = self.stream.as_ref().map(|(s, _)| s.status()).unwrap_or_default();

        egui::TopBottomPanel::bottom("videoctl").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if !streaming {
                    if ui.add(egui::Button::new(RichText::new("▶ TV yayınını izle").size(15.0)).fill(Color32::from_rgb(40, 90, 150))).clicked() {
                        self.start_stream(ctx);
                    }
                } else if ui.button(RichText::new("■ Yayını durdur").size(15.0)).clicked() {
                    self.stop_stream();
                }
                if ui.button(if self.fullscreen { "Tam ekrandan çık" } else { "⛶ Tam ekran" }).clicked() {
                    let f = !self.fullscreen;
                    self.set_fullscreen(ctx, f);
                }
                ui.label("Bilgisayar sesi:");
                if ui.add(egui::Slider::new(&mut self.volume, 0.0..=2.0).show_value(false)).changed() {
                    if let Some((sh, _)) = &self.stream {
                        sh.set_volume(self.volume);
                    }
                }
                ui.label(RichText::new(&stream_status).weak());
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().frame(egui::Frame::default().fill(Color32::BLACK)).show(ctx, |ui| {
            let avail = ui.available_rect_before_wrap();
            let resp = ui.allocate_rect(avail, egui::Sense::click());
            if let Some(tex) = &self.texture {
                let [w, h] = tex.size();
                let scale = (avail.width() / w as f32).min(avail.height() / h as f32);
                let rect = egui::Rect::from_center_size(avail.center(), Vec2::new(w as f32, h as f32) * scale);
                ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            } else {
                let msg = if streaming { stream_status.as_str() } else { "Yayın kapalı — \"TV yayınını izle\" düğmesine basın" };
                ui.painter().text(avail.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(18.0), Color32::GRAY);
            }
            if resp.double_clicked() {
                let f = !self.fullscreen;
                self.set_fullscreen(ctx, f);
            }
        });
    }
}

impl eframe::App for LgApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Yeni eşleştirme yapıldıysa ayarları yeniden oku
        if self.shared.lock().unwrap().paired && self.cfg.pairing_key.is_none() {
            self.cfg = load_config();
        }
        if self.last_refresh.elapsed() > Duration::from_secs(15) {
            self.last_refresh = Instant::now();
            if self.shared.lock().unwrap().paired {
                self.send(Job::Refresh);
            }
            ctx.request_repaint_after(Duration::from_secs(15));
        }
        self.keyboard(ctx);
        if !self.fullscreen {
            self.connection_bar(ctx);
            self.remote_panel(ctx);
        }
        self.video_area(ctx);
    }
}

impl Drop for LgApp {
    fn drop(&mut self) {
        if let Some((sh, h)) = self.stream.take() {
            sh.stop.store(true, Ordering::Relaxed);
            let _ = h.join();
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--kesif") | Some("--discover") => {
            let devs = discovery::discover(Duration::from_secs(3));
            if devs.is_empty() {
                println!("TV bulunamadı");
            }
            for d in devs {
                println!("{}\t{}\t{}", d.ip, d.model, d.mac);
            }
            return Ok(());
        }
        Some("--test-hls") if args.len() >= 4 => {
            // Geliştirici testi: şifreli bir HLS akışını pencere açmadan çözer.
            let key = roap::hex_to_bytes(&args[3]).expect("anahtar hex olmalı");
            match stream::test_play(&args[2], key, Duration::from_secs(6)) {
                Ok((v, a)) => println!("video kare: {v}, ses örnek: {a}"),
                Err(e) => println!("HATA: {e}"),
            }
            return Ok(());
        }
        _ => {}
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LG Kumanda")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("LG Kumanda", options, Box::new(|cc| Ok(Box::new(LgApp::new(cc)))))
}
