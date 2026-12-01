//! 桌宠视图：立在桌面上的立绘 + 按键触发的对话气泡。

use eframe::egui;

use crate::app::avatar::Avatar;

/// 气泡预留的顶部高度。
pub const BUBBLE_HEIGHT: f32 = 96.0;

/// 画出立绘，占满剩余空间。
pub fn avatar(ui: &mut egui::Ui, avatar: &mut Avatar) {
    avatar.show(ui, ui.available_height());
}

/// 浮在立绘上方的气泡，`alpha` 负责淡入淡出。
///
/// `typed` 是最近输入的文字（为空时只显示台词），`persona` 是洛琪希的反应。
pub fn bubble(context: &egui::Context, typed: Option<&str>, persona: &str, alpha: f32) {
    let typed = typed.map(compact).unwrap_or_default();

    /// 白底上的正文颜色。
    const TEXT: egui::Color32 = egui::Color32::from_rgb(28, 28, 32);
    /// 白底上的次要文字颜色。
    const MUTED: egui::Color32 = egui::Color32::from_rgb(96, 96, 104);

    egui::Area::new(egui::Id::new("roxy-bubble"))
        .anchor(egui::Align2::CENTER_TOP, egui::Vec2::ZERO)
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
                .inner_margin(egui::Margin::symmetric(14, 10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 3],
                    blur: 16,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(40),
                })
                .show(ui, |ui| {
                    ui.set_max_width(250.0);
                    if typed.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(persona).size(15.0).color(TEXT),
                            )
                            .wrap(),
                        );
                    } else {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&typed).size(15.0).color(TEXT))
                                .wrap(),
                        );
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(persona).size(11.5).color(MUTED),
                            )
                            .wrap(),
                        );
                    }
                });
        });
}

/// 压成一行、只保留尾部，避免长文本把气泡撑爆。
fn compact(typed: &str) -> String {
    /// 气泡里最多显示多少个字符。
    const MAX: usize = 28;

    let flattened: String = typed
        .chars()
        .map(|character| match character {
            '\n' => ' ',
            other => other,
        })
        .collect();
    let count = flattened.chars().count();
    if count <= MAX {
        return flattened;
    }
    let skip = count - MAX;
    let start = flattened
        .char_indices()
        .nth(skip)
        .map(|(index, _)| index)
        .unwrap_or(0);
    format!("…{}", &flattened[start..])
}

#[cfg(test)]
mod tests {
    use super::compact;

    #[test]
    fn keeps_short_text_and_tails_long_text() {
        assert_eq!(compact("hi"), "hi");
        assert_eq!(compact("a\nb"), "a b");

        let long = "0123456789".repeat(4);
        let tail = compact(&long);
        assert!(tail.starts_with('…'));
        assert_eq!(tail.chars().count(), 29);
        assert!(tail.ends_with(&long[long.len() - 5..]));
    }
}
