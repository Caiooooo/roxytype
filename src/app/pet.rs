//! 桌宠视图：立在桌面上的立绘 + 模型台词气泡。

use eframe::egui;

use crate::app::avatar::Avatar;

/// 气泡预留的顶部高度（缩放前的基准值）。
pub const BUBBLE_HEIGHT: f32 = 96.0;
/// 气泡顶部相对窗口顶部的偏移：让气泡底部靠近立绘头部，而不是悬在窗口最上面。
const BUBBLE_TOP_OFFSET: f32 = 64.0;

/// 画出立绘，占满剩余空间。
pub fn avatar(ui: &mut egui::Ui, avatar: &mut Avatar) {
    avatar.show(ui, ui.available_height());
}

/// 浮在立绘上方的气泡，`alpha` 负责淡入淡出，`scale` 跟随窗口缩放。
///
/// 只显示模型给出的台词；按键与拼音组合不出现在界面上。
pub fn bubble(context: &egui::Context, text: &str, alpha: f32, scale: f32) {
    let scale = scale.clamp(0.5, 2.5);
    /// 白底上的正文颜色。
    const TEXT: egui::Color32 = egui::Color32::from_rgb(28, 28, 32);

    egui::Area::new(egui::Id::new("roxy-bubble"))
        .anchor(
            egui::Align2::CENTER_TOP,
            egui::Vec2::new(0.0, BUBBLE_TOP_OFFSET * scale),
        )
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(context, |ui| {
            ui.set_opacity(alpha.clamp(0.0, 1.0));
            egui::Frame::NONE
                // 半透明白底：桌面会透出来一点，但文字仍然清晰。
                .fill(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 216))
                .stroke(egui::Stroke::new(
                    1.0,
                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 18),
                ))
                .corner_radius(14)
                .inner_margin(egui::Margin::symmetric(
                    (14.0 * scale).round() as i8,
                    (10.0 * scale).round() as i8,
                ))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 3],
                    blur: 16,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(40),
                })
                .show(ui, |ui| {
                    ui.set_max_width(250.0 * scale);
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).size(15.0 * scale).color(TEXT))
                            .wrap(),
                    );
                });
        });
}
