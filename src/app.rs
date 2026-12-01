use std::time::{Duration, Instant};

use eframe::egui;

use crate::keys::{self, Edge, Key, KeyEvent, NamedKey};

mod activity;
mod avatar;
mod pet;

/// 窗口在缩放 1.0 时的尺寸。缩放只改这个基准值乘以比例。
pub const BASE_SIZE: [f32; 2] = [300.0, 380.0];
/// 窗口贴近主屏右下角时留的边距。
const CORNER_MARGIN: egui::Vec2 = egui::vec2(48.0, 96.0);
/// 缩放范围与步进。
const SCALE_MIN: f32 = 0.6;
const SCALE_MAX: f32 = 2.0;
const SCALE_STEP: f32 = 0.1;

/// 停止输入多久之后才请模型开口。
const LLM_DEBOUNCE: Duration = Duration::from_millis(1200);
/// 模型回复在气泡里停留多久。
const REPLY_HOLD: Duration = Duration::from_secs(6);
/// 回复淡出时长。
const REPLY_FADE: Duration = Duration::from_millis(400);

pub struct RoxyApp {
    listener: keys::Listener,
    activity: activity::Activity,
    avatar: avatar::Avatar,
    /// 拼音输入法引擎：组合、候选与提交。
    ime: crate::ime::Ime,
    /// 本机模型客户端；`ROXY_LLM=0` 时不可用。
    llm: crate::llm::Llm,
    /// 正在流式接收的回复，展示前会经 [`crate::llm::tidy_reply`] 整理。
    reply: String,
    /// 最近一次收到回复增量或结束的时间，用来决定气泡何时收起。
    reply_at: Option<Instant>,
    /// 上一次真正发出去的片段，避免同一段文字重复请求。
    sent_snippet: String,
    /// 找不到中文字体时的提示，用气泡展示。
    font_warning: Option<&'static str>,
    /// 是否使用透明窗口；`ROXY_OPAQUE=1` 时强制关闭。
    transparency: bool,
    /// 首帧向 DWM 声明透明合成，只做一次。
    dwm_applied: bool,
    /// 首帧把无边框窗口摆到主屏右下角。
    placed: bool,
    /// 系统托盘图标；Windows 之外为 `None`。Drop 时移除图标。
    _tray: Option<crate::tray::Tray>,
    /// 启动收进托盘的阶段：0 首帧保持透明、1 待隐藏、2 已完成。
    hide_stage: u8,
    /// 鼠标滚轮/快捷键调整的显示比例。
    scale: f32,
    /// 已经同步到窗口尺寸的比例，避免每帧重复发命令。
    applied_scale: f32,
    /// Ctrl 是否按住：缩放快捷键需要它，避免和普通打字冲突。
    ctrl: bool,
}

impl RoxyApp {
    pub fn new(creation: &eframe::CreationContext<'_>) -> Self {
        let context = creation.egui_ctx.clone();
        // 兜底开关：设了 ROXY_OPAQUE 就完全不做透明窗口。
        let transparency = std::env::var_os("ROXY_OPAQUE").is_none();

        // egui 默认字体没有 CJK 字形，先把系统里可用的中文字体挂上。
        // Windows 构建关掉了控制台窗口，失败原因要能在气泡里看到。
        let font_warning = match crate::fonts::install(&context) {
            Some(path) => {
                eprintln!("中文字体：{path}");
                None
            }
            None => {
                eprintln!("未找到可用中文字体，中文可能显示为方框");
                Some("未找到系统中文字体，中文可能显示为方框；可用 ROXY_CJK_FONT 指定字体文件。")
            }
        };

        // 词典有几 MB，放在后台线程里预解析，避免第一次按键时卡住界面。
        let _ = std::thread::Builder::new()
            .name("roxy-rime".to_owned())
            .spawn(crate::rime::warm_up);

        // 模型请求在独立线程里跑；每个增量都唤醒界面重绘。收进托盘时不唤醒，
        // 避免隐藏窗口上的空转重绘。
        let llm_context = context.clone();
        let llm = crate::llm::Llm::spawn(move || {
            if crate::tray::pet_visible() {
                llm_context.request_repaint();
            }
        });

        // 监听线程收到按键时主动唤醒界面；空闲或收在托盘里时不产生无意义重绘。
        let listener = keys::Listener::start(move || {
            if crate::tray::pet_visible() {
                context.request_repaint();
            }
        });

        // 托盘图标从启动时就挂上；创建失败就保持正常窗口显示。
        let tray = crate::tray::Tray::start(&creation.egui_ctx);

        Self {
            listener,
            activity: activity::Activity::default(),
            avatar: avatar::Avatar::default(),
            ime: crate::ime::Ime::new(),
            llm,
            reply: String::new(),
            reply_at: None,
            sent_snippet: String::new(),
            font_warning,
            transparency,
            dwm_applied: false,
            placed: false,
            hide_stage: if start_hidden() && tray.is_some() {
                0
            } else {
                2
            },
            _tray: tray,
            scale: initial_scale(),
            applied_scale: 1.0,
            ctrl: false,
        }
    }

    /// 首帧拿到窗口句柄后，向 DWM 再声明一次逐像素透明合成。
    fn apply_transparency(&mut self, frame: &eframe::Frame) {
        if self.dwm_applied {
            return;
        }
        self.dwm_applied = true;
        if !self.transparency {
            return;
        }
        if crate::window::enable_transparency(frame) {
            eprintln!("窗口透明：DWM 逐像素合成已启用");
        } else {
            eprintln!("窗口透明：DWM 调用失败，退回不透明深色底");
            self.transparency = false;
        }
    }

    /// 首次渲染时把窗口放到主屏右下角（多显示器下按主屏计算）。
    fn place_once(&mut self, context: &egui::Context) {
        if self.placed {
            return;
        }
        // 首帧可能还拿不到显示器尺寸，留到下一帧再试，避免窗口停在默认位置。
        let Some(monitor) = context.input(|input| input.viewport().monitor_size) else {
            return;
        };
        let size = context
            .input(|input| input.viewport().inner_rect.map(|rect| rect.size()))
            .unwrap_or_else(base_size);
        self.move_to_corner(context, monitor, size);
        self.placed = true;
    }

    /// 把窗口摆到主屏右下角，`size` 是窗口（缩放后）的尺寸。
    fn move_to_corner(&self, context: &egui::Context, monitor: egui::Vec2, size: egui::Vec2) {
        let position = egui::pos2(
            (monitor.x - size.x - CORNER_MARGIN.x).max(0.0),
            (monitor.y - size.y - CORNER_MARGIN.y).max(0.0),
        );
        context.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
    }

    /// 比例变化时重设窗口大小，并让窗口右下角停在原位。
    fn sync_window(&mut self, context: &egui::Context) {
        if (self.scale - self.applied_scale).abs() < f32::EPSILON {
            return;
        }
        self.applied_scale = self.scale;
        let size = base_size() * self.scale;
        // 先按旧窗口的右下角算新位置，再改尺寸，视觉上就是从右下角缩放。
        if let Some(outer) = context.input(|input| input.viewport().outer_rect) {
            let position = egui::pos2(
                (outer.max.x - size.x).max(0.0),
                (outer.max.y - size.y).max(0.0),
            );
            context.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
        }
        context.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
    }

    /// 缩放快捷键：Ctrl+`=` / Ctrl+`-`（含小键盘），Ctrl+0 复位。
    /// 返回 true 表示按键已被缩放消费，不再交给输入法。
    fn handle_zoom(&mut self, event: KeyEvent) -> bool {
        if let Key::Named(NamedKey::LeftControl | NamedKey::RightControl) = event.key {
            self.ctrl = event.edge == Edge::Down;
            return false;
        }
        if event.edge != Edge::Down || !self.ctrl {
            return false;
        }
        let Some(next) = zoom_target(self.scale, event.key) else {
            return false;
        };
        self.scale = next;
        true
    }

    /// 监听异常时的提示文字；正常时不显示任何常驻文字。
    fn listener_notice(&self) -> Option<String> {
        match self.listener.status() {
            keys::Status::Running | keys::Status::Starting => None,
            keys::Status::Stopped => Some("键盘监听已停止".to_owned()),
            keys::Status::Failed(reason) => Some(format!("无法监听全局键盘：{reason}")),
        }
    }

    /// 吸收模型事件：增量进 `reply`，失败时把原因直接显示出来。
    fn poll_llm(&mut self, now: Instant) {
        for event in self.llm.poll() {
            match event {
                crate::llm::Event::Started => self.reply.clear(),
                crate::llm::Event::Delta(text) => {
                    self.reply.push_str(&text);
                    self.reply_at = Some(now);
                }
                crate::llm::Event::Done => self.reply_at = Some(now),
                crate::llm::Event::Failed(message) => {
                    // 不静默失败：把原因直接摆到气泡里。
                    self.reply = message;
                    self.reply_at = Some(now);
                }
            }
        }
    }

    /// 停止输入一小会儿后，把用户刚提交的文字交给本机模型。
    fn maybe_ask_llm(&mut self, now: Instant) {
        let snippet = self.ime.committed().trim();
        if snippet.is_empty() {
            self.sent_snippet.clear();
            return;
        }

        let idle = self.activity.idle_for(now);
        if !should_ask_llm(
            self.llm.enabled(),
            self.llm.busy(),
            snippet,
            &self.sent_snippet,
            idle,
        ) {
            return;
        }

        if self.llm.request(snippet) {
            self.sent_snippet = snippet.to_owned();
        }
    }

    /// 回复的淡出进度。
    fn reply_alpha(&self, now: Instant) -> f32 {
        let Some(at) = self.reply_at else {
            return 0.0;
        };
        let age = now.duration_since(at);
        if age > REPLY_HOLD + REPLY_FADE {
            0.0
        } else if age > REPLY_HOLD {
            1.0 - (age - REPLY_HOLD).as_secs_f32() / REPLY_FADE.as_secs_f32()
        } else {
            1.0
        }
    }
}

/// 启动时是否收进托盘；默认直接显示，`ROXY_START_HIDDEN=1` 可改为只在托盘里。
fn start_hidden() -> bool {
    std::env::var_os("ROXY_START_HIDDEN").is_some()
}

/// 窗口基准尺寸，缩放只按比例乘它。
fn base_size() -> egui::Vec2 {
    egui::vec2(BASE_SIZE[0], BASE_SIZE[1])
}

/// 启动时的缩放比例，可用 `ROXY_SCALE` 覆盖（0.6–2.0）。
fn initial_scale() -> f32 {
    std::env::var("ROXY_SCALE")
        .ok()
        .and_then(|value| value.trim().parse::<f32>().ok())
        .map_or(1.0, |scale| scale.clamp(SCALE_MIN, SCALE_MAX))
}

/// 缩放键换算成目标比例；不是缩放键时返回 `None`。
fn zoom_target(scale: f32, key: Key) -> Option<f32> {
    let next = match key {
        Key::Char('=') | Key::Char('+') | Key::Named(NamedKey::NumpadAdd) => scale + SCALE_STEP,
        Key::Char('-') | Key::Char('_') | Key::Named(NamedKey::NumpadSubtract) => {
            scale - SCALE_STEP
        }
        Key::Char('0') | Key::Named(NamedKey::Numpad(0)) => 1.0,
        _ => return None,
    };
    Some(next.clamp(SCALE_MIN, SCALE_MAX))
}

/// 是否需要为这段文字发起一次模型请求。
fn should_ask_llm(
    enabled: bool,
    busy: bool,
    snippet: &str,
    sent: &str,
    idle: Option<Duration>,
) -> bool {
    enabled
        && !busy
        && !snippet.is_empty()
        && snippet != sent
        && idle.is_some_and(|idle| idle > LLM_DEBOUNCE)
}

/// 气泡里要显示的文字：启动异常优先，其次是模型台词；原始输入永远不显示。
fn bubble_text(notice: Option<String>, reply: &str, reply_alpha: f32) -> Option<(String, f32)> {
    if let Some(notice) = notice {
        return Some((notice, 1.0));
    }
    if !reply.is_empty() && reply_alpha > 0.0 {
        return Some((reply.to_owned(), reply_alpha));
    }
    None
}

impl eframe::App for RoxyApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // 立绘窗口要透明：默认的半透明深灰底会在桌面上留一块。
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        self.apply_transparency(frame);
        self.place_once(context);
        if let Some(hwnd) = crate::window::window_handle(frame) {
            crate::tray::set_pet_hwnd(hwnd);
        }

        // 启动时默认收进托盘：首帧什么都不画，让 eframe 强制显示窗口时是透明的；
        // 第二帧再把它隐藏，用户看不到立绘闪一下。
        match self.hide_stage {
            0 => {
                self.hide_stage = 1;
                context.request_repaint();
                return;
            }
            1 => {
                crate::tray::hide_pet();
                self.hide_stage = 2;
            }
            _ => {}
        }

        let now = Instant::now();
        let events = self.listener.poll();
        for event in &events {
            self.activity.apply(*event, now);
            if !self.handle_zoom(*event) {
                self.ime.handle(*event, now);
            }
        }
        self.sync_window(context);
        self.ime.expire(now);
        self.poll_llm(now);
        self.maybe_ask_llm(now);
        self.avatar.react(&events);
        self.avatar.tick(now, self.activity.idle_for(now));

        let panel_frame = if self.transparency {
            egui::Frame::NONE
        } else {
            // DWM 合成不可用时给一层固定的深色底，避免主题色变成刺眼的白色。
            egui::Frame::NONE.fill(egui::Color32::from_rgb(24, 24, 30))
        };
        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(context, |ui| {
                // 顶部留给气泡，立绘贴在窗口下半部分。
                ui.add_space(pet::BUBBLE_HEIGHT * self.scale);
                pet::avatar(ui, &mut self.avatar);
            });

        // 气泡只展示模型给出的台词；按键回显与拼音组合都不显示。
        // 监听/字体异常仍然优先展示，方便排查启动问题。
        let reply = crate::llm::tidy_reply(&self.reply);
        let reply_alpha = self.reply_alpha(now);
        let bubble = bubble_text(
            self.font_warning
                .map(str::to_owned)
                .or_else(|| self.listener_notice()),
            &reply,
            reply_alpha,
        );
        let bubble_alpha = bubble.as_ref().map_or(0.0, |(_, alpha)| *alpha);

        if let Some((text, alpha)) = &bubble {
            pet::bubble(context, text, *alpha, self.scale);
        }

        // 拖动立绘移动窗口由 `Avatar` 处理；Esc 退出。
        if context.input(|input| input.key_pressed(egui::Key::Escape)) {
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let interval = if self.avatar.is_animating() {
            Duration::from_millis(16)
        } else if bubble_alpha > 0.0 && bubble_alpha < 0.999 {
            Duration::from_millis(50)
        } else {
            Duration::from_secs(1)
        };
        // 收进托盘后不再排重绘：隐藏窗口收不到绘制消息时会让事件循环空转。
        if !crate::tray::pet_visible() {
            return;
        }
        context.request_repaint_after(interval);
    }
}

#[cfg(test)]
mod tests {
    use super::{LLM_DEBOUNCE, SCALE_MAX, SCALE_MIN, bubble_text, should_ask_llm, zoom_target};
    use crate::keys::{Key, NamedKey};
    use std::time::Duration;

    #[test]
    fn zoom_steps_and_clamps_on_ctrl_shortcuts() {
        assert_eq!(zoom_target(1.0, Key::Char('=')), Some(1.1));
        assert_eq!(zoom_target(1.0, Key::Char('-')), Some(0.9));
        assert_eq!(
            zoom_target(SCALE_MAX, Key::Char('=')),
            Some(SCALE_MAX),
            "上限不再放大"
        );
        assert_eq!(
            zoom_target(SCALE_MIN, Key::Char('-')),
            Some(SCALE_MIN),
            "下限不再缩小"
        );
        assert_eq!(zoom_target(0.8, Key::Char('0')), Some(1.0), "Ctrl+0 复位");
        assert_eq!(zoom_target(1.0, Key::Named(NamedKey::NumpadAdd)), Some(1.1));
        assert_eq!(zoom_target(1.0, Key::Char('a')), None, "普通按键不缩放");
    }

    #[test]
    fn bubble_shows_only_notice_or_model_reply() {
        assert_eq!(bubble_text(None, "", 1.0), None, "没有回复时不出气泡");
        assert_eq!(
            bubble_text(None, "今天好累", 0.8),
            Some(("今天好累".to_owned(), 0.8))
        );
        assert_eq!(
            bubble_text(Some("字体缺失".to_owned()), "今天好累", 0.5),
            Some(("字体缺失".to_owned(), 1.0)),
            "启动异常优先于台词"
        );
    }

    #[test]
    fn asks_only_after_a_pause_with_new_text() {
        let quiet = Some(LLM_DEBOUNCE + Duration::from_millis(50));

        assert!(should_ask_llm(true, false, "今天好累", "", quiet));
        assert!(
            !should_ask_llm(true, false, "今天好累", "今天好累", quiet),
            "同一段文字不重复请求"
        );
        assert!(
            !should_ask_llm(true, false, "今天好累", "", Some(Duration::from_millis(10))),
            "还在打字时不打扰"
        );
        assert!(!should_ask_llm(true, false, "", "", quiet));
        assert!(
            !should_ask_llm(false, false, "今天好累", "", quiet),
            "ROXY_LLM=0 时不请求"
        );
        assert!(
            !should_ask_llm(true, true, "今天好累", "", quiet),
            "请求进行中不排队"
        );
    }
}
