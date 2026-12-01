//! 中文字体装载。
//!
//! egui 自带字体（Ubuntu-Light / Hack / NotoEmoji）没有 CJK 字形，中文会变成方框。
//! 这里从系统字体里挑一份可用的中文字体，挂到 `Proportional` / `Monospace` 家族末尾：
//! 拉丁字符仍用 egui 默认字体，缺字时回退到中文字体。
//!
//! 字体不随仓库分发；`.ttc/.otc` 是字体集合，用 `FontData::index` 指定具体字面
//! （例如 Noto Sans CJK 里 2 号是简体中文）。可用 `ROXY_CJK_FONT` /
//! `ROXY_CJK_FONT_INDEX` 覆盖自动探测结果。

use std::path::Path;
use std::sync::Arc;

use eframe::egui;

const FONT_NAME: &str = "roxy-cjk";

/// 候选字体：`(文件路径, 集合内的字面序号)`。
#[cfg(target_os = "windows")]
fn candidates() -> Vec<(String, u32)> {
    // 系统字体目录由 %SystemRoot% 决定，不写死盘符。
    let root = std::env::var("SystemRoot")
        .or_else(|_| std::env::var("WINDIR"))
        .unwrap_or_else(|_| "C:\\Windows".to_owned());
    // 微软雅黑 / 黑体 / 宋体 / 等线，Windows 10+ 至少有一份。
    [
        "msyh.ttc",
        "msyh.ttf",
        "simhei.ttf",
        "simsun.ttc",
        "Deng.ttf",
    ]
    .into_iter()
    .map(|name| (format!("{root}\\Fonts\\{name}"), 0))
    .collect()
}

#[cfg(target_os = "linux")]
fn candidates() -> Vec<(String, u32)> {
    // Noto Sans CJK：0 JP / 1 KR / 2 SC / 3 TC / 4 HK。
    const LIST: &[(&str, u32)] = &[
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
        (
            "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
            0,
        ),
        ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 2),
        (
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            2,
        ),
        ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
        ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
        ("/usr/share/fonts/truetype/arphic/uming.ttc", 0),
        (
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            0,
        ),
    ];
    LIST.iter()
        .map(|(path, index)| ((*path).to_owned(), *index))
        .collect()
}

#[cfg(target_os = "macos")]
fn candidates() -> Vec<(String, u32)> {
    const LIST: &[(&str, u32)] = &[
        ("/System/Library/Fonts/PingFang.ttc", 0),
        ("/System/Library/Fonts/STHeiti Light.ttc", 0),
        ("/System/Library/Fonts/Supplemental/Songti.ttc", 0),
        ("/Library/Fonts/Arial Unicode.ttf", 0),
    ];
    LIST.iter()
        .map(|(path, index)| ((*path).to_owned(), *index))
        .collect()
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn candidates() -> Vec<(String, u32)> {
    Vec::new()
}

/// 给上下文装上中文回退字体，返回实际使用的字体路径（便于排查）。
pub fn install(context: &egui::Context) -> Option<String> {
    let (path, data) = load()?;

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(FONT_NAME.to_owned(), Arc::new(data));
    // 追加到末尾：拉丁字符继续用默认字体，只有缺字时才回退。
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push(FONT_NAME.to_owned());
    }
    context.set_fonts(fonts);

    Some(path)
}

fn load() -> Option<(String, egui::FontData)> {
    if let Ok(path) = std::env::var("ROXY_CJK_FONT") {
        let index = std::env::var("ROXY_CJK_FONT_INDEX")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        match read(&path, index) {
            Some(data) => return Some((path, data)),
            None => eprintln!("ROXY_CJK_FONT={path} 不可用，改用系统字体"),
        }
    }

    for (path, index) in candidates() {
        if let Some(data) = read(&path, index) {
            return Some((path, data));
        }
    }
    None
}

fn read(path: &str, index: u32) -> Option<egui::FontData> {
    let bytes = std::fs::read(Path::new(path)).ok()?;
    if !is_supported(&bytes, index) {
        return None;
    }
    let mut data = egui::FontData::from_owned(bytes);
    data.index = index;
    Some(data)
}

/// 粗检文件头，避免把损坏文件或越界的集合序号交给字体解析器（那会在首帧 panic）。
fn is_supported(bytes: &[u8], index: u32) -> bool {
    if bytes.starts_with(b"ttcf") {
        // TTC 头：tag(4) version(4) numFonts(4) offsets...
        let count = bytes
            .get(8..12)
            .map(|raw| u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]))
            .unwrap_or(0);
        return index < count;
    }
    let standalone = bytes.starts_with(&[0x00, 0x01, 0x00, 0x00])
        || bytes.starts_with(b"OTTO")
        || bytes.starts_with(b"true")
        || bytes.starts_with(b"typ1");
    standalone && index == 0
}

#[cfg(test)]
mod tests {
    use super::{is_supported, load};

    fn ttc_header(faces: u32) -> Vec<u8> {
        let mut bytes = Vec::from(*b"ttcf");
        bytes.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
        bytes.extend_from_slice(&faces.to_be_bytes());
        bytes
    }

    #[test]
    fn accepts_single_face_containers() {
        assert!(is_supported(&[0x00, 0x01, 0x00, 0x00, 0, 0], 0));
        assert!(is_supported(b"OTTO....", 0));
        assert!(!is_supported(b"OTTO....", 1));
        assert!(!is_supported(b"junkjunk", 0));
        assert!(!is_supported(&[], 0));
    }

    #[test]
    fn checks_collection_index_against_face_count() {
        let collection = ttc_header(3);
        assert!(is_supported(&collection, 2));
        assert!(!is_supported(&collection, 3));
    }

    #[test]
    fn installed_font_covers_chinese_when_available() {
        let Some(_) = load() else {
            eprintln!("当前环境没有可用中文字体，跳过该用例");
            return;
        };

        let context = eframe::egui::Context::default();
        let path = super::install(&context).expect("字体应已装载");
        assert!(!path.is_empty());

        // 字体图集在第一帧才建立，先跑一帧再检查字形覆盖。
        let _ = context.run(Default::default(), |_| {});

        let font_id = eframe::egui::FontId::proportional(16.0);
        assert!(context.fonts(|fonts| fonts.has_glyphs(&font_id, "洛琪希键盘监听")));
        assert!(context.fonts(|fonts| fonts.has_glyphs(&font_id, "Roxy keys")));
    }
}
