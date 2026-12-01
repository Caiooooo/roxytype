// Windows 上不要额外的控制台窗口：双击启动时只留 GUI 主窗口。
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use eframe::egui;

mod app;
mod fonts;
mod ime;
mod keys;
mod llm;
mod rime;
mod window;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        // 桌宠形态：透明、无边框、置顶的独立立绘窗口。
        viewport: egui::ViewportBuilder::default()
            .with_title("Roxy")
            .with_inner_size(app::BASE_SIZE)
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top(),
        ..Default::default()
    };

    eframe::run_native(
        "Roxy - 键盘桌宠",
        options,
        Box::new(|creation_context| Ok(Box::new(app::RoxyApp::new(creation_context)))),
    )
}
