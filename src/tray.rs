//! Windows 系统托盘图标。
//!
//! 桌宠启动后显示在屏幕右下角，同时在通知区域（任务栏右下角的「^」里）挂一个图标：
//! 左键图标显示 / 收起立绘，右键图标弹出菜单（显示、隐藏、开机启动、退出）。
//! 托盘窗口和 eframe 主窗口在同一个线程，winit 的消息循环负责把托盘回调派发到这里，
//! 因此不需要额外的消息线程。

#[cfg(target_os = "windows")]
mod imp {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};

    use eframe::egui;
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WIN32_ERROR, WPARAM,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_SZ, RegCloseKey,
        RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        GetCursorPos, GetWindowRect, HICON, HMENU, IDI_APPLICATION, LoadIconW, MF_CHECKED,
        MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW, RegisterWindowMessageW,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
        SetWindowPos, ShowWindow, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_USER,
        WNDCLASSW,
    };
    use windows::core::{PCWSTR, w};

    /// 收进托盘时把窗口挪到屏幕外。窗口保持 `WS_VISIBLE`，winit 仍能收到绘制消息，
    /// 事件循环不会因为隐藏窗口收不到 `WM_PAINT` 而空转。
    const OFFSCREEN: i32 = -32_000;

    /// 托盘图标回调消息。
    const WM_TRAY: u32 = WM_USER + 1;
    /// 托盘图标 id。
    const TRAY_UID: u32 = 1;
    const MENU_TOGGLE: usize = 1;
    const MENU_EXIT: usize = 2;
    const MENU_AUTOSTART: usize = 3;

    /// 开机启动写在当前用户的 Run 项里，不需要管理员权限。
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VALUE: &str = "RoxyType";
    /// 记录用户是否已经做过选择；没有记录时首次启动默认加入开机启动。
    const APP_KEY: &str = r"Software\RoxyType";
    const INIT_VALUE: &str = "AutostartInitialized";

    /// 立绘窗口的 HWND；首帧之后才拿得到。
    static PET_HWND: AtomicIsize = AtomicIsize::new(0);
    /// 立绘当前是否显示。收进托盘后不再请求重绘，窗口也不在用户视野里。
    static PET_VISIBLE: AtomicBool = AtomicBool::new(true);
    /// 收进托盘前窗口所在的位置，显示时原样恢复。
    static PET_X: AtomicI32 = AtomicI32::new(i32::MIN);
    static PET_Y: AtomicI32 = AtomicI32::new(i32::MIN);
    /// 「任务栏重建」广播消息（资源管理器重启后要重新加回图标）。
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    /// 应用注入的 egui 上下文：托盘操作后需要唤醒界面重绘。
    static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

    /// 托盘图标句柄。Drop 时移除图标并销毁托盘窗口。
    pub struct Tray {
        hwnd: isize,
    }

    impl Tray {
        /// 注册托盘窗口并添加图标。失败时返回 `None`，调用方保持正常窗口显示。
        pub fn start(context: &egui::Context) -> Option<Self> {
            let _ = CONTEXT.set(context.clone());
            init_autostart();

            // SAFETY: 都是 Win32 窗口/图标 API，参数均为当前进程内的有效句柄。
            unsafe {
                let module = GetModuleHandleW(None).ok()?;
                let instance = HINSTANCE(module.0);
                let class_name = w!("RoxyTrayWindow");

                let class = WNDCLASSW {
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: instance,
                    lpszClassName: class_name,
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    eprintln!("托盘：窗口类注册失败");
                    return None;
                }

                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class_name,
                    w!("Roxy"),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    HWND::default(),
                    HMENU::default(),
                    instance,
                    None,
                )
                .ok()?;

                TASKBAR_CREATED.store(
                    RegisterWindowMessageW(w!("TaskbarCreated")),
                    Ordering::Relaxed,
                );

                if !Shell_NotifyIconW(NIM_ADD, &notify_data(hwnd)).as_bool() {
                    eprintln!("托盘：图标添加失败");
                    let _ = DestroyWindow(hwnd);
                    return None;
                }

                eprintln!("托盘：图标已添加");
                Some(Self {
                    hwnd: hwnd.0 as isize,
                })
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            if self.hwnd == 0 {
                return;
            }
            // SAFETY: hwnd 是本进程创建、尚未销毁的托盘窗口。
            unsafe {
                let window = HWND(self.hwnd as *mut core::ffi::c_void);
                let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(window));
                let _ = DestroyWindow(window);
            }
        }
    }

    /// 记住立绘窗口句柄，托盘左键与菜单都靠它显示/隐藏。
    pub fn set_pet_hwnd(hwnd: isize) {
        if hwnd != 0 {
            PET_HWND.store(hwnd, Ordering::Relaxed);
        }
    }

    /// 把立绘收进托盘（启动时与右键菜单都会用）。
    pub fn hide_pet() {
        let raw = PET_HWND.load(Ordering::Relaxed);
        if raw == 0 {
            return;
        }
        let pet = HWND(raw as *mut core::ffi::c_void);
        // SAFETY: 句柄来自 eframe 主窗口，进程内有效。
        unsafe {
            let mut rect = RECT::default();
            if GetWindowRect(pet, &mut rect).is_ok() {
                PET_X.store(rect.left, Ordering::Relaxed);
                PET_Y.store(rect.top, Ordering::Relaxed);
            }
            let _ = SetWindowPos(
                pet,
                HWND::default(),
                OFFSCREEN,
                OFFSCREEN,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        PET_VISIBLE.store(false, Ordering::Relaxed);
    }

    /// 把立绘从屏幕外挪回原来的位置。
    fn show_pet() {
        let raw = PET_HWND.load(Ordering::Relaxed);
        if raw == 0 {
            return;
        }
        let pet = HWND(raw as *mut core::ffi::c_void);
        let x = PET_X.load(Ordering::Relaxed);
        let y = PET_Y.load(Ordering::Relaxed);
        // SAFETY: 句柄来自 eframe 主窗口，进程内有效。
        unsafe {
            // 正常情况下窗口一直是 WS_VISIBLE，这里只是保证从托盘恢复后一定能看到。
            let _ = ShowWindow(pet, SW_SHOWNOACTIVATE);
            if x != i32::MIN && y != i32::MIN {
                let _ = SetWindowPos(
                    pet,
                    HWND::default(),
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            let _ = SetForegroundWindow(pet);
        }
        PET_VISIBLE.store(true, Ordering::Relaxed);
        if let Some(context) = CONTEXT.get() {
            context.request_repaint();
        }
    }

    /// 立绘是否应该显示。收进托盘后为 `false`，界面据此停止请求重绘。
    pub fn pet_visible() -> bool {
        PET_VISIBLE.load(Ordering::Relaxed)
    }

    /// 托盘窗口过程：鼠标事件、菜单命令、任务栏重建。
    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let taskbar_created = TASKBAR_CREATED.load(Ordering::Relaxed);
        // SAFETY: 回调由系统在托盘窗口的消息循环里调用。
        unsafe {
            match msg {
                WM_TRAY => {
                    match (lparam.0 as u32) & 0xFFFF {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => toggle_pet(),
                        WM_RBUTTONUP => show_menu(hwnd),
                        _ => {}
                    }
                    LRESULT(0)
                }
                WM_COMMAND => {
                    match (wparam.0 & 0xFFFF) as usize {
                        MENU_TOGGLE => toggle_pet(),
                        MENU_AUTOSTART => toggle_autostart(),
                        MENU_EXIT => quit(hwnd),
                        _ => {}
                    }
                    LRESULT(0)
                }
                WM_DESTROY => LRESULT(0),
                _ if taskbar_created != 0 && msg == taskbar_created => {
                    // 资源管理器重启后托盘被清空，重新加一次图标。
                    let _ = Shell_NotifyIconW(NIM_ADD, &notify_data(hwnd));
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    /// 左键：显示 / 收起立绘。
    fn toggle_pet() {
        if PET_VISIBLE.load(Ordering::Relaxed) {
            hide_pet();
        } else {
            show_pet();
        }
    }

    /// 右键：弹出托盘菜单。
    fn show_menu(hwnd: HWND) {
        // SAFETY: 菜单在本次调用内创建并销毁。
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let toggle = if PET_VISIBLE.load(Ordering::Relaxed) {
                w!("隐藏到托盘")
            } else {
                w!("显示 Roxy")
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE, toggle);
            let autostart_flags = if run_value_exists() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(menu, autostart_flags, MENU_AUTOSTART, w!("开机启动"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("退出"));

            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, point.x, point.y, 0, hwnd, None);
            let _ = DestroyMenu(menu);
            // 让菜单在点击空白处时正常消失。
            let _ = PostMessageW(hwnd, 0, WPARAM(0), LPARAM(0));
        }
    }

    /// 菜单「退出」：先撤图标，再让主窗口走正常的关闭流程。
    fn quit(hwnd: HWND) {
        // SAFETY: 托盘窗口与主窗口都由本进程拥有。
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd));
            let raw = PET_HWND.load(Ordering::Relaxed);
            if raw != 0 {
                let _ = PostMessageW(
                    HWND(raw as *mut core::ffi::c_void),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    /// 首次运行时默认加入开机启动；用户手动关掉后不再自动加回来。
    fn init_autostart() {
        let initialized = autostart_initialized();
        if run_value_exists() {
            // exe 可能被移动过，顺便把登录命令刷新成当前路径。
            write_run_value();
        } else if !initialized {
            if write_run_value() {
                eprintln!("开机启动：已加入当前用户启动项");
            }
        }
        if !initialized {
            mark_autostart_initialized();
        }
    }

    /// 托盘菜单里勾选 / 取消「开机启动」。
    fn toggle_autostart() {
        let enabled = if run_value_exists() {
            remove_run_value()
        } else {
            write_run_value()
        };
        if enabled {
            mark_autostart_initialized();
        }
        eprintln!(
            "开机启动：{}",
            if run_value_exists() {
                "已开启"
            } else {
                "已关闭"
            }
        );
    }

    /// 当前用户的 Run 项里是否有本程序。菜单勾选状态也用它来判断。
    fn run_value_exists() -> bool {
        // SAFETY: 只读取 HKCU 下的注册表键。
        unsafe {
            let key_name = wide(RUN_KEY);
            let mut key = HKEY::default();
            if !success(RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_name.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut key,
            )) {
                return false;
            }
            let value = wide(RUN_VALUE);
            let mut size = 0u32;
            let code = RegQueryValueExW(
                key,
                PCWSTR(value.as_ptr()),
                None,
                None,
                None,
                Some(&mut size),
            );
            let _ = RegCloseKey(key);
            success(code)
        }
    }

    /// 把带引号的 exe 路径写进 Run 项。
    fn write_run_value() -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let command = format!("\"{}\"", exe.display());
        let data = wide(&command);
        let bytes =
            unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };

        // SAFETY: 只写入 HKCU 下的 Run 键，不需要管理员权限。
        unsafe {
            let key_name = wide(RUN_KEY);
            let mut key = HKEY::default();
            if !success(RegCreateKeyW(
                HKEY_CURRENT_USER,
                PCWSTR(key_name.as_ptr()),
                &mut key,
            )) {
                return false;
            }
            let value = wide(RUN_VALUE);
            let code = RegSetValueExW(key, PCWSTR(value.as_ptr()), 0, REG_SZ, Some(bytes));
            let _ = RegCloseKey(key);
            success(code)
        }
    }

    /// 从 Run 项里删除本程序；本来就不存在也算成功。
    fn remove_run_value() -> bool {
        // SAFETY: 只操作 HKCU 下的 Run 键。
        unsafe {
            let key_name = wide(RUN_KEY);
            let mut key = HKEY::default();
            if !success(RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_name.as_ptr()),
                0,
                KEY_SET_VALUE,
                &mut key,
            )) {
                return false;
            }
            let value = wide(RUN_VALUE);
            let code = RegDeleteValueW(key, PCWSTR(value.as_ptr()));
            let _ = RegCloseKey(key);
            success(code) || code.0 == ERROR_FILE_NOT_FOUND.0
        }
    }

    /// `AutostartInitialized` 记录用户是否已经做过选择。
    fn autostart_initialized() -> bool {
        // SAFETY: 只读取 HKCU 下的自己的键。
        unsafe {
            let key_name = wide(APP_KEY);
            let mut key = HKEY::default();
            if !success(RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_name.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut key,
            )) {
                return false;
            }
            let value = wide(INIT_VALUE);
            let mut data = [0u8; 4];
            let mut size = data.len() as u32;
            let mut kind = REG_DWORD;
            let code = RegQueryValueExW(
                key,
                PCWSTR(value.as_ptr()),
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut size),
            );
            let _ = RegCloseKey(key);
            success(code)
                && kind.0 == REG_DWORD.0
                && size >= data.len() as u32
                && u32::from_ne_bytes(data) != 0
        }
    }

    fn mark_autostart_initialized() {
        let data = 1u32.to_ne_bytes();
        // SAFETY: 只写入 HKCU 下的自己的键。
        unsafe {
            let key_name = wide(APP_KEY);
            let mut key = HKEY::default();
            if !success(RegCreateKeyW(
                HKEY_CURRENT_USER,
                PCWSTR(key_name.as_ptr()),
                &mut key,
            )) {
                return;
            }
            let value = wide(INIT_VALUE);
            let _ = RegSetValueExW(
                key,
                PCWSTR(value.as_ptr()),
                0,
                REG_DWORD,
                Some(data.as_slice()),
            );
            let _ = RegCloseKey(key);
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn success(code: WIN32_ERROR) -> bool {
        code.0 == 0
    }

    /// 构造托盘图标数据；提示文字不足的部分保持 0 结尾。
    fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW::default();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = TRAY_UID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = load_icon();
        for (slot, unit) in data.szTip.iter_mut().zip("Roxy 桌宠".encode_utf16()) {
            *slot = unit;
        }
        data
    }

    /// 用 exe 里的图标资源（build.rs 以 id 1 写入），失败时退回系统默认图标。
    fn load_icon() -> HICON {
        // SAFETY: 只读取本进程的图标资源。
        unsafe {
            if let Ok(module) = GetModuleHandleW(None) {
                if let Ok(icon) = LoadIconW(HINSTANCE(module.0), PCWSTR(1 as *const u16)) {
                    return icon;
                }
            }
            LoadIconW(HINSTANCE::default(), IDI_APPLICATION).unwrap_or_default()
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{Tray, hide_pet, pet_visible, set_pet_hwnd};

/// 其他平台暂时不提供托盘，启动时保持正常显示。
#[cfg(not(target_os = "windows"))]
pub struct Tray;

#[cfg(not(target_os = "windows"))]
impl Tray {
    pub fn start(_context: &eframe::egui::Context) -> Option<Self> {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_pet_hwnd(_hwnd: isize) {}

#[cfg(not(target_os = "windows"))]
pub fn hide_pet() {}

#[cfg(not(target_os = "windows"))]
pub fn pet_visible() -> bool {
    true
}
