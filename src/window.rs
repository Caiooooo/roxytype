//! 窗口层面的透明支持。
//!
//! Windows 的 DWM 默认把窗口当成不透明卡片，只有应用显式声明后才按窗口 alpha
//! 逐像素合成。winit 建窗时会调一次 `DwmEnableBlurBehindWindow`，但 eframe/glutin
//! 创建透明窗口的过程中这次调用可能被丢掉，结果就是渲染本身是透明的、DWM 却把黑底
//! 当不透明画出来（emilk/egui#4451、srwi/keypeek#16）。
//!
//! 这里在首帧拿到窗口句柄后显式再声明一次，让透明变成确定行为。

#[cfg(target_os = "windows")]
pub fn enable_transparency(frame: &eframe::Frame) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, HGDIOBJ};

    let Ok(handle) = frame.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);

    unsafe {
        // 空 blur 区域表示「整窗使用窗口自身的 alpha」，即逐像素透明。
        let region = CreateRectRgn(0, 0, -1, -1);
        if region.is_invalid() {
            return false;
        }
        let behind = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: true.into(),
            hRgnBlur: region,
            fTransitionOnMaximized: false.into(),
        };
        let enabled = DwmEnableBlurBehindWindow(hwnd, &behind).is_ok();
        let _ = DeleteObject(HGDIOBJ(region.0));
        enabled
    }
}

/// 其他平台由窗口系统直接支持透明，不需要额外处理。
#[cfg(not(target_os = "windows"))]
pub fn enable_transparency(_frame: &eframe::Frame) -> bool {
    true
}

/// 取出窗口的原生句柄，托盘需要用它显示 / 隐藏立绘。
#[cfg(target_os = "windows")]
pub fn window_handle(frame: &eframe::Frame) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = frame.window_handle().ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(win32.hwnd.get())
}

/// 其他平台暂不支持托盘，不需要原生句柄。
#[cfg(not(target_os = "windows"))]
pub fn window_handle(_frame: &eframe::Frame) -> Option<isize> {
    None
}
