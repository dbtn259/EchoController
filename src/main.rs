#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! 에코 컨트롤러: 마이크 소리에 에코·리버브를 걸어 스피커로 내보낸다.
//! 설정·로그 등 어떤 파일도 만들지 않고, Windows 설정도 바꾸지 않는다. 끄면 원래 상태 그대로.
mod audio;
mod dsp;
mod hotkey;

use audio::{Device, Engine, Shared};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};
use hotkey::{key_name, Action};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

// ---- 팔레트: 청록 포인트 하나 + 어두운/밝은 테마(저장하지 않음, 항상 어두운 테마로 시작)
static LIGHT: AtomicBool = AtomicBool::new(false);
fn light() -> bool { LIGHT.load(Relaxed) }
fn pick(dark: (u8, u8, u8), lite: (u8, u8, u8)) -> Color32 { let c = if light() { lite } else { dark }; Color32::from_rgb(c.0, c.1, c.2) }
fn bg() -> Color32 { pick((0x10, 0x14, 0x1a), (0xf2, 0xf4, 0xf7)) }
fn card_bg() -> Color32 { pick((0x19, 0x1f, 0x27), (0xff, 0xff, 0xff)) }
fn track_bg() -> Color32 { pick((0x2a, 0x32, 0x3d), (0xe1, 0xe6, 0xed)) }
fn accent() -> Color32 { pick((0x2e, 0xd3, 0xc2), (0x0f, 0x9e, 0x90)) }
fn text() -> Color32 { pick((0xe8, 0xec, 0xf1), (0x1b, 0x21, 0x29)) }
fn muted() -> Color32 { pick((0x8a, 0x95, 0xa3), (0x6b, 0x76, 0x85)) }
fn warn() -> Color32 { pick((0xf2, 0xa6, 0x3b), (0xc2, 0x7a, 0x12)) }
fn red() -> Color32 { pick((0xef, 0x5a, 0x5a), (0xd6, 0x45, 0x45)) }
fn btn_off() -> Color32 { pick((0x22, 0x29, 0x33), (0xea, 0xee, 0xf3)) }
fn btn_on() -> Color32 { pick((0x12, 0x3d, 0x3a), (0xd3, 0xf4, 0xf0)) }

/// Windows '앱 모드' 설정(밝게=true). 읽기만 한다. 읽을 수 없으면 None
fn system_light() -> Option<bool> {
    use windows::Win32::System::Registry::*;
    let mut v = 0u32;
    let mut sz = 4u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            windows::core::w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz))
    };
    r.is_ok().then_some(v != 0)
}

/// 현재 테마로 egui 기본 위젯 색 설정
fn apply_visuals(ctx: &egui::Context) {
    let mut v = if light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = bg();
    v.window_fill = card_bg();
    v.override_text_color = Some(text());
    let hov = pick((0x34, 0x3d, 0x4a), (0xd5, 0xdc, 0xe5));
    let act = pick((0x3c, 0x46, 0x54), (0xc8, 0xd1, 0xdc));
    v.widgets.inactive.weak_bg_fill = track_bg();
    v.widgets.inactive.bg_fill = track_bg();
    v.widgets.hovered.weak_bg_fill = hov;
    v.widgets.active.weak_bg_fill = act;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.rounding = Rounding::same(8.0);
        w.bg_stroke = Stroke::NONE;
    }
    v.selection.bg_fill = accent().gamma_multiply(0.35);
    ctx.set_visuals(v);
}

const DEFAULT_VOL: f32 = 0.5; // 원래 크기
const DEFAULT_ECHO: f32 = 0.35;
const DEFAULT_REV: f32 = 0.30;
const STEP: f32 = 0.1; // 단축키 한 번에 10%

/// 엔진 켜기/끄기. UI와 단축키 스레드가 함께 쓴다(창이 최소화돼도 단축키로 켜고 끌 수 있게).
struct Ctl { engine: Option<Engine>, mic_id: String, out_id: String, error: Option<String> }
impl Ctl {
    fn turn_on(&mut self, sh: &Arc<Shared>) {
        self.stop(sh);
        self.error = None;
        sh.on.store(true, Relaxed);
        self.engine = Some(Engine::start(self.mic_id.clone(), self.out_id.clone(), sh.clone()));
    }
    fn stop(&mut self, sh: &Shared) {
        sh.on.store(false, Relaxed);
        if let Some(mut e) = self.engine.take() { e.stop(); }
    }
    fn is_on(&self) -> bool { self.engine.as_ref().map_or(false, |e| e.running()) }
    fn toggle(&mut self, sh: &Arc<Shared>) { if self.is_on() { self.stop(sh) } else { self.turn_on(sh) } }
}

fn nudge(a: &AtomicU32, d: f32) { audio::st(a, ((audio::get(a) + d) * 10.0).round().clamp(0.0, 10.0) / 10.0); }

struct App {
    shared: Arc<Shared>,
    ctl: Arc<Mutex<Ctl>>,
    mics: Vec<Device>,
    outs: Vec<Device>,
    level: f32,
    glow: f32,
    /// true: Windows 테마를 따름. 테마 버튼을 누르면 false(직접 고른 테마 유지)
    follow_system: bool,
    last_theme_check: std::time::Instant,
    hotkey_failed: Arc<Mutex<Vec<&'static str>>>,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        // 한글: Windows 기본 글꼴(맑은 고딕)을 읽기만 함
        let mut fonts = egui::FontDefinitions::default();
        for (name, path) in [("malgun", r"C:\Windows\Fonts\malgun.ttf"), ("malgunbd", r"C:\Windows\Fonts\malgunbd.ttf")] {
            if let Ok(b) = std::fs::read(path) { fonts.font_data.insert(name.into(), egui::FontData::from_owned(b)); }
        }
        if fonts.font_data.contains_key("malgun") {
            fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "malgun".into());
        }
        let bold = if fonts.font_data.contains_key("malgunbd") { "malgunbd" } else { "malgun" };
        fonts.families.insert(egui::FontFamily::Name("bold".into()), vec![bold.into(), "malgun".into()]);
        cc.egui_ctx.set_fonts(fonts);

        LIGHT.store(system_light().unwrap_or(false), Relaxed);
        apply_visuals(&cc.egui_ctx);
        cc.egui_ctx.style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 8.0);
            s.spacing.button_padding = Vec2::new(10.0, 6.0);
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(15.0));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(15.0));
        });

        let shared = Arc::new(Shared::default());
        audio::st(&shared.volume, DEFAULT_VOL);
        audio::st(&shared.echo, DEFAULT_ECHO);
        audio::st(&shared.reverb, DEFAULT_REV);
        let ctl = Arc::new(Mutex::new(Ctl { engine: None, mic_id: String::new(), out_id: String::new(), error: None }));
        let hotkey_failed = Arc::new(Mutex::new(vec![]));
        {
            let (sh, ctl, ctx, failed) = (shared.clone(), ctl.clone(), cc.egui_ctx.clone(), hotkey_failed.clone());
            hotkey::start(move |a| {
                match a {
                    Action::Toggle => ctl.lock().unwrap().toggle(&sh),
                    Action::EchoDown => nudge(&sh.echo, -STEP),
                    Action::EchoUp => nudge(&sh.echo, STEP),
                    Action::RevDown => nudge(&sh.reverb, -STEP),
                    Action::RevUp => nudge(&sh.reverb, STEP),
                    Action::VolDown => nudge(&sh.volume, -STEP),
                    Action::VolUp => nudge(&sh.volume, STEP),
                }
                ctx.request_repaint();
            }, move |bad| *failed.lock().unwrap() = bad);
        }
        App { shared, ctl, mics: audio::list(true), outs: audio::list(false), level: 0.0, glow: 0.0, follow_system: true, last_theme_check: std::time::Instant::now(), hotkey_failed }
    }
}

fn bold(size: f32) -> FontId { FontId::new(size, egui::FontFamily::Name("bold".into())) }

/// 단축키 칩
fn chip(ui: &mut egui::Ui, text: &str) {
    egui::Frame::none().fill(track_bg()).rounding(5.0).inner_margin(egui::Margin::symmetric(7.0, 2.0)).show(ui, |ui| {
        ui.label(RichText::new(text).font(bold(12.0)).color(muted()));
    });
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none().fill(card_bg()).rounding(14.0).inner_margin(egui::Margin::symmetric(16.0, 12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// 원형 전원 버튼. 켜지면 청록색으로 빛남(glow 0..1 애니메이션)
fn power_button(ui: &mut egui::Ui, glow: f32) -> bool {
    let size = Vec2::splat(132.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let rad = 50.0;
    // 바깥 빛(겹친 반투명 원)
    for i in 0..10 {
        let t = i as f32 / 10.0;
        p.circle_filled(c, rad + 14.0 * (1.0 - t), accent().gamma_multiply(0.035 * glow * (0.3 + t)));
    }
    let hover = r.hovered();
    let fill = btn_off().lerp_to_gamma(btn_on(), glow);
    p.circle_filled(c, rad, if hover { fill.gamma_multiply(1.15) } else { fill });
    p.circle_stroke(c, rad, Stroke::new(3.0f32, track_bg().lerp_to_gamma(accent(), glow)));
    // 전원 아이콘: 위가 열린 호 + 세로선
    let icon = muted().lerp_to_gamma(if light() { accent() } else { Color32::WHITE }, glow);
    let ir = 17.0;
    let pts: Vec<Pos2> = (0..=40).map(|i| {
        let a = (-60.0f32 + 300.0 * i as f32 / 40.0 - 90.0).to_radians() + std::f32::consts::PI;
        Pos2::new(c.x + ir * a.sin(), c.y - ir * a.cos())
    }).collect();
    p.add(egui::Shape::line(pts, Stroke::new(4.0f32, icon)));
    p.line_segment([c + Vec2::new(0.0, -ir - 4.0), c + Vec2::new(0.0, -3.0)], Stroke::new(4.0f32, icon));
    if hover { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
    r.clicked()
}

/// 굵은 트랙 슬라이더(드래그·클릭·휠·더블클릭 기본값)
fn big_slider(ui: &mut egui::Ui, a: &AtomicU32, def: f32) {
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click_and_drag());
    let pad = 11.0;
    let x0 = rect.left() + pad;
    let x1 = rect.right() - pad;
    if r.double_clicked() {
        audio::st(a, def);
    } else if r.dragged() || r.clicked() {
        if let Some(pos) = r.interact_pointer_pos() { audio::st(a, ((pos.x - x0) / (x1 - x0)).clamp(0.0, 1.0)); }
    }
    if r.hovered() {
        let wheel = ui.input(|i| i.raw_scroll_delta.y);
        if wheel != 0.0 { audio::st(a, (audio::get(a) + wheel.signum() * 0.05).clamp(0.0, 1.0)); }
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let v = audio::get(a);
    let p = ui.painter();
    let cy = rect.center().y;
    let track = Rect::from_min_max(Pos2::new(x0, cy - 4.0), Pos2::new(x1, cy + 4.0));
    p.rect_filled(track, 4.0, track_bg());
    let kx = x0 + (x1 - x0) * v;
    p.rect_filled(Rect::from_min_max(track.min, Pos2::new(kx, track.max.y)), 4.0, accent());
    let active = r.hovered() || r.dragged();
    if active { p.circle_filled(Pos2::new(kx, cy), 15.0, accent().gamma_multiply(0.18)); }
    p.circle_filled(Pos2::new(kx, cy), 11.5, pick((0x0b, 0x0e, 0x12), (0xbf, 0xc8, 0xd3))); // 테두리(밝은 테마에서 흰 카드와 구분)
    p.circle_filled(Pos2::new(kx, cy), 10.0, Color32::WHITE);
    p.circle_filled(Pos2::new(kx, cy), 4.0, accent());
}

/// 제목 · 큰 숫자 · 단축키 칩 · 슬라이더 한 장
fn control_card(ui: &mut egui::Ui, title: &str, sub: &str, a: &AtomicU32, def: f32, down: Action, up: Action) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new(title).font(bold(16.0)));
                ui.label(RichText::new(sub).size(12.0).color(muted()));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.0}%", audio::get(a) * 100.0)).font(bold(24.0)).color(accent()));
                ui.add_space(6.0);
                chip(ui, &format!("{} +", key_name(up)));
                chip(ui, &format!("{} -", key_name(down)));
            });
        });
        big_slider(ui, a, def);
    });
}

/// 칸으로 나뉜 입력 레벨 미터
fn level_meter(ui: &mut egui::Ui, level: f32, active: bool) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 10.0), Sense::hover());
    let p = ui.painter();
    let n = 32;
    let gap = 3.0;
    let seg = (w - gap * (n as f32 - 1.0)) / n as f32;
    let lit = (((20.0 * level.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0) * n as f32).round() as usize;
    for i in 0..n {
        let x = rect.left() + i as f32 * (seg + gap);
        let r = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(seg, rect.height()));
        let hot = if i >= n - 3 { red() } else if i >= n - 9 { warn() } else { accent() };
        p.rect_filled(r, 2.0, if active && i < lit { hot } else { track_bg() });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let ctl = self.ctl.clone();
        let mut c = ctl.lock().unwrap();
        // 오디오 스레드가 오류로 멈췄는지 확인
        if let Some(e) = c.engine.as_ref().and_then(|e| e.error.lock().unwrap().take()) {
            c.error = Some(e);
            c.stop(&self.shared);
        }
        let on = c.is_on();
        // 시스템 테마 따라가기(2초마다 확인, 버튼으로 직접 고르면 중단)
        if self.follow_system && self.last_theme_check.elapsed().as_secs() >= 2 {
            self.last_theme_check = std::time::Instant::now();
            if let Some(l) = system_light() { if l != light() { LIGHT.store(l, Relaxed); apply_visuals(ctx); } }
        }
        let raw = audio::get(&self.shared.level);
        audio::st(&self.shared.level, 0.0);
        self.level = if raw > self.level { raw } else { self.level * 0.88 };
        self.glow += ((if on { 1.0 } else { 0.0 }) - self.glow) * 0.2;

        egui::CentralPanel::default().frame(egui::Frame::none().fill(bg()).inner_margin(egui::Margin::symmetric(18.0, 14.0))).show(ctx, |ui| {
            // ---- 머리말
            ui.horizontal(|ui| {
                ui.label(RichText::new("에코 컨트롤러").font(bold(20.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (icon, tip) = if light() { ("🌙", "어두운 화면으로 (기본: Windows 설정 따름)") } else { ("☀", "밝은 화면으로 (기본: Windows 설정 따름)") };
                    if ui.add_sized([30.0, 26.0], egui::Button::new(RichText::new(icon).size(15.0).color(muted()))).on_hover_text(tip).clicked() {
                        LIGHT.store(!light(), Relaxed);
                        self.follow_system = false;
                        apply_visuals(ctx);
                    }
                    let (txt, col) = if on { ("● 켜짐", accent()) } else { ("● 꺼짐", muted()) };
                    egui::Frame::none().fill(if on { accent().gamma_multiply(0.15) } else { track_bg() }).rounding(10.0).inner_margin(egui::Margin::symmetric(10.0, 3.0))
                        .show(ui, |ui| ui.label(RichText::new(txt).font(bold(13.0)).color(col)));
                });
            });

            // ---- 전원 버튼
            ui.vertical_centered(|ui| {
                if power_button(ui, self.glow) { c.toggle(&self.shared); }
                ui.horizontal(|ui| {
                    let label = if on { "누르면 꺼집니다" } else { "누르면 켜집니다" };
                    let tw = 140.0;
                    ui.add_space((ui.available_width() - tw) / 2.0);
                    ui.label(RichText::new(label).size(13.0).color(muted()));
                    chip(ui, key_name(Action::Toggle));
                });
                let status = if on {
                    c.engine.as_ref().and_then(|e| e.info.lock().unwrap().as_ref().map(|i| format!("{} → {}  ·  지연 약 {:.0} ms", short(&i.mic), short(&i.out), i.latency_ms))).unwrap_or_else(|| "연결 중…".into())
                } else { "마이크 소리를 에코와 함께 스피커로 내보냅니다".into() };
                ui.label(RichText::new(status).size(12.0).color(muted()));
                if let Some(e) = &c.error { ui.label(RichText::new(e).size(13.0).color(warn())); }
            });
            ui.add_space(4.0);

            // ---- 입력 레벨
            ui.label(RichText::new("마이크 입력").size(12.0).color(muted()));
            level_meter(ui, self.level, on);
            ui.add_space(6.0);

            // ---- 조절 카드
            control_card(ui, "마이크 볼륨", "50% = 원래 크기", &self.shared.volume, DEFAULT_VOL, Action::VolDown, Action::VolUp);
            control_card(ui, "에코", "0.25초 간격 메아리", &self.shared.echo, DEFAULT_ECHO, Action::EchoDown, Action::EchoUp);
            control_card(ui, "리버브", "넓은 방의 울림", &self.shared.reverb, DEFAULT_REV, Action::RevDown, Action::RevUp);

            // ---- 장치
            ui.add_space(4.0);
            let (m, refresh) = device_row(ui, "🎤", "mic", &self.mics, &mut c.mic_id, true);
            let (o, _) = device_row(ui, "🔊", "out", &self.outs, &mut c.out_id, false);
            if refresh { self.mics = audio::list(true); self.outs = audio::list(false); }
            if (m || o) && on { c.turn_on(&self.shared); }
            ui.vertical_centered(|ui| {
                let bad = self.hotkey_failed.lock().unwrap().clone();
                if bad.is_empty() {
                    ui.label(RichText::new("단축키는 유튜브 전체 화면에서도 동작 · 더블클릭 = 기본값").size(11.5).color(muted()));
                } else {
                    // 에코 컨트롤러가 이미 켜져 있거나 다른 프로그램이 같은 키를 쓰는 경우
                    let msg = if bad.len() == hotkey::KEYS.len() { "에코 컨트롤러가 이미 켜져 있어 단축키를 쓸 수 없어요".to_string() } else { format!("다른 프로그램이 사용 중인 단축키: {}", bad.join(" ")) };
                    ui.label(RichText::new(msg).size(11.5).color(warn()));
                }
            });
            // ---- 제작자
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let info = format!("v{} · made by dbtn259 · ", env!("CARGO_PKG_VERSION"));
                let link = "GitHub";
                let w = ui.fonts(|f| f.layout_no_wrap(format!("{info}{link}"), FontId::proportional(11.5), muted()).size().x);
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new(info).size(11.5).color(muted()));
                let r = ui.add(egui::Label::new(RichText::new(link).size(11.5).color(accent()).underline()).sense(Sense::click()));
                if r.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
                if r.on_hover_text(REPO_URL).clicked() { open_repo(); }
            });
        });
        // 켜져 있거나 애니메이션 중이면 부드럽게, 꺼져 있으면 가끔만 다시 그림
        ctx.request_repaint_after(std::time::Duration::from_millis(if on || self.glow > 0.01 { 33 } else { 200 }));
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) { self.ctl.lock().unwrap().stop(&self.shared); }
}

const REPO_URL: &str = "https://github.com/dbtn259/EchoController";

/// 고정된 저장소 주소를 기본 브라우저로 연다
fn open_repo() {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe { ShellExecuteW(None, windows::core::w!("open"), &windows::core::HSTRING::from(REPO_URL), None, None, SW_SHOWNORMAL); }
}

/// 장치 이름에서 괄호 속 드라이버 이름을 줄임
fn short(name: &str) -> String { name.split('(').next().unwrap_or(name).trim().to_string() }

/// 장치 선택 줄. 반환: (바뀜, 새로고침 눌림)
fn device_row(ui: &mut egui::Ui, icon: &str, id: &str, list: &[Device], cur: &mut String, with_refresh: bool) -> (bool, bool) {
    let mut changed = false;
    let mut refresh = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(15.0));
        let right = 36.0;
        let name = list.iter().find(|d| &d.id == cur).map(|d| d.name.clone()).unwrap_or_else(|| "Windows 기본 장치".into());
        egui::ComboBox::from_id_salt(id).width(ui.available_width() - right).selected_text(RichText::new(name).size(13.5)).show_ui(ui, |ui| {
            if ui.selectable_label(cur.is_empty(), "Windows 기본 장치").clicked() { cur.clear(); changed = true; }
            for d in list {
                if ui.selectable_label(&d.id == cur, &d.name).clicked() { *cur = d.id.clone(); changed = true; }
            }
        });
        if with_refresh && ui.add_sized([28.0, 28.0], egui::Button::new(RichText::new("↻").size(16.0).color(muted()))).on_hover_text("장치 목록 새로고침").clicked() { refresh = true; }
    });
    (changed, refresh)
}

/// 창 아이콘: 남색 원 + 흰 마이크 + 청록 에코 물결 (코드로 그림, 파일 불필요)
fn icon() -> egui::IconData {
    let n = 64usize;
    let mut px = vec![0u8; n * n * 4];
    let c = n as f32 / 2.0;
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - c).powi(2) + (fy - c).powi(2)).sqrt();
            let mut col = None;
            if d < 31.0 { col = Some([0x19, 0x1f, 0x27]); }
            let (ax, ay) = (fx - 26.0, fy - 30.0);
            let ad = (ax * ax + ay * ay).sqrt();
            if ax > 6.0 && ((ad - 17.0).abs() < 2.2 || (ad - 25.0).abs() < 2.2) && d < 29.0 { col = Some([0x2e, 0xd3, 0xc2]); }
            if ((fx - 26.0) / 8.0).powi(2) + ((fy - 26.0) / 11.0).powi(2) <= 1.0 { col = Some([0xff, 0xff, 0xff]); }
            if (fx - 26.0).abs() < 2.5 && fy > 36.0 && fy < 50.0 { col = Some([0xff, 0xff, 0xff]); }
            if let Some(rgb) = col {
                let i = (y * n + x) * 4;
                px[i..i + 3].copy_from_slice(&rgb);
                px[i + 3] = 255;
            }
        }
    }
    egui::IconData { rgba: px, width: n as u32, height: n as u32 }
}

fn main() {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("에코 컨트롤러").with_inner_size([400.0, 742.0])
            .with_resizable(false).with_maximize_button(false).with_icon(icon()),
        ..Default::default()
    };
    let _ = eframe::run_native("에코 컨트롤러", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))));
}
