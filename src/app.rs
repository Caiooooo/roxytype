use std::time::{Duration, Instant};

use eframe::egui;

use crate::keys;

mod activity;
mod avatar;
mod pet;

pub struct RoxyApp {
    listener: keys::Listener,
    activity: activity::Activity,
    avatar: avatar::Avatar,
    /// 找不到中文字体时的提示，用气泡展示。
    font_warning: Option<&'static str>,
    /// 是否使用透明窗口；`ROXY_OPAQUE=1` 时强制关闭。
    transparency: bool,
    /// 首帧向 DWM 声明透明合成，只做一次。
    dwm_applied: bool,
    /// 首帧把无边框窗口摆到主屏右下角。
    placed: bool,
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

        // 监听线程收到按键时主动唤醒界面；空闲时不产生无意义重绘。
        let listener = keys::Listener::start(move || context.request_repaint());
        Self {
            listener,
            activity: activity::Activity::default(),
            avatar: avatar::Avatar::default(),
            font_warning,
            transparency,
            dwm_applied: false,
            placed: false,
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
        self.placed = true;

        let Some(monitor) = context.input(|input| input.viewport().monitor_size) else {
            return;
        };
        let size = context
            .input(|input| input.viewport().inner_rect.map(|rect| rect.size()))
            .unwrap_or_else(|| egui::vec2(300.0, 380.0));
        let position = egui::pos2(
            (monitor.x - size.x - 48.0).max(0.0),
            (monitor.y - size.y - 96.0).max(0.0),
        );
        context.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
    }

    /// 监听异常时的提示文字；正常时不显示任何常驻文字。
    fn listener_notice(&self) -> Option<String> {
        match self.listener.status() {
            keys::Status::Running | keys::Status::Starting => None,
            keys::Status::Stopped => Some("键盘监听已停止".to_owned()),
            keys::Status::Failed(reason) => Some(format!("无法监听全局键盘：{reason}")),
        }
    }
}

impl eframe::App for RoxyApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // 立绘窗口要透明：默认的半透明深灰底会在桌面上留一块。
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        self.apply_transparency(frame);
        self.place_once(context);

        let now = Instant::now();
        let events = self.listener.poll();
        for event in &events {
            self.activity.apply(*event, now);
        }
        self.activity.expire(now);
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
                ui.add_space(pet::BUBBLE_HEIGHT);
                pet::avatar(ui, &mut self.avatar);
            });

        // 气泡：监听/字体异常优先，其次是刚按键的输入回显。
        let notice = self
            .font_warning
            .map(str::to_owned)
            .or_else(|| self.listener_notice());
        let bubble = self.activity.bubble(now);
        let bubble_alpha = match (&notice, &bubble) {
            (Some(text), _) => {
                pet::bubble(context, None, text, 1.0);
                1.0
            }
            (None, Some(bubble)) => {
                pet::bubble(context, Some(bubble.typed), bubble.persona, bubble.alpha);
                bubble.alpha
            }
            (None, None) => 0.0,
        };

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
        context.request_repaint_after(interval);
    }
}
