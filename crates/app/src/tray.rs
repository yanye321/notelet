//! 托盘图标与「关闭到托盘」。
//!
//! Windows 用 `Shell_NotifyIconW`：建一个不显示的顶层窗口接收托盘消息，消息由 gpui 主线程的消息循环分发，
//! 不需要额外线程或定时器。窗口过程里只往通道里发命令，真正的处理在 gpui 的任务里，避免在系统回调里碰 `App`。
//!
//! macOS 不做菜单栏图标：关闭窗口时「保留在程序坞」（见 `workbench::closing`），这里的函数什么也不做。

use futures::channel::mpsc::UnboundedSender;
use gpui_kit::Window;

/// 托盘发给应用的命令。
// macOS 的托盘还没实现，这些命令与文案在那里不会被构造或读取。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    NewTab,
    Quit,
}

/// 托盘图标的提示与右键菜单文案。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone)]
pub struct TrayLabels {
    pub tooltip: String,
    pub show: String,
    pub new_tab: String,
    pub quit: String,
}

/// 托盘图标，存活期间显示，drop 时移除。
pub struct Tray {
    #[cfg(target_os = "windows")]
    _inner: windows_tray::TrayIcon,
}

impl Tray {
    /// 显示托盘图标。单击图标发 [`TrayCommand::Show`]，右键弹出菜单。
    #[cfg(target_os = "windows")]
    pub fn new(labels: TrayLabels, sender: UnboundedSender<TrayCommand>) -> Option<Self> {
        match windows_tray::TrayIcon::new(labels, sender) {
            Ok(inner) => Some(Self { _inner: inner }),
            Err(error) => {
                log::warn!("creating tray icon: {error}");
                None
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    pub fn new(_: TrayLabels, _: UnboundedSender<TrayCommand>) -> Option<Self> {
        None
    }
}

/// 隐藏窗口，任务栏按钮随之消失。
pub fn hide_window(window: &Window) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = windows_tray::hwnd(window) {
        windows_tray::hide(hwnd);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

/// 把窗口恢复显示并带到前台；窗口本来就显示着时只激活。
pub fn show_window(window: &mut Window) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = windows_tray::hwnd(window) {
        windows_tray::show(hwnd);
    }
    window.activate_window();
}

#[cfg(target_os = "windows")]
mod windows_tray {
    use std::cell::RefCell;

    use futures::channel::mpsc::UnboundedSender;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
        DestroyWindow, GetCursorPos, HICON, IDI_APPLICATION, IMAGE_ICON, IsIconic, IsWindowVisible,
        LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_SEPARATOR, MF_STRING, PostMessageW,
        RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SW_HIDE, SW_RESTORE,
        SW_SHOW, SetForegroundWindow, ShowWindowAsync, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        TrackPopupMenu, WINDOW_EX_STYLE, WM_APP, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
        WS_OVERLAPPED,
    };
    use windows::core::{PCWSTR, w};

    use super::{TrayCommand, TrayLabels};

    /// 托盘图标的回调消息。
    const WM_TRAY: u32 = WM_APP + 1;
    const TRAY_ID: u32 = 1;
    /// 托盘图标在 exe 资源里的 ID，与 `build.rs` 写入的一致。
    const TRAY_ICON_RESOURCE: u16 = 2;
    const MENU_SHOW: usize = 1;
    const MENU_NEW_TAB: usize = 2;
    const MENU_QUIT: usize = 3;

    struct State {
        hwnd: HWND,
        labels: TrayLabels,
        sender: UnboundedSender<TrayCommand>,
        /// 从资源加载的托盘图标；加载失败时为 `None`，退回系统默认图标。
        icon: Option<HICON>,
        /// 资源管理器重启后广播的消息，收到时重新添加图标。
        taskbar_created: u32,
    }

    // 托盘窗口在 gpui 主线程上创建，窗口过程也只在这个线程上调用。
    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    pub(super) struct TrayIcon;

    impl TrayIcon {
        pub(super) fn new(
            labels: TrayLabels,
            sender: UnboundedSender<TrayCommand>,
        ) -> windows::core::Result<Self> {
            // SAFETY：以下都是在当前线程上创建和使用自己的窗口，参数都是有效的本地值。
            unsafe {
                let instance = GetModuleHandleW(None)?;
                let class = WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance.into(),
                    lpszClassName: w!("NoteletTray"),
                    ..Default::default()
                };
                // 类已注册过（图标关了又开）时返回 0，不影响建窗口。
                RegisterClassW(&class);
                // 不显示的顶层窗口：消息专用窗口（HWND_MESSAGE）收不到 TaskbarCreated 广播。
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("NoteletTray"),
                    w!(""),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                )?;
                let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
                let icon = load_tray_icon();
                STATE.with_borrow_mut(|state| {
                    *state = Some(State {
                        hwnd,
                        labels,
                        sender,
                        icon,
                        taskbar_created,
                    });
                });
                add_icon();
            }
            Ok(Self)
        }
    }

    impl Drop for TrayIcon {
        fn drop(&mut self) {
            let Some(state) = STATE.with_borrow_mut(Option::take) else {
                return;
            };
            // SAFETY：删除自己添加的图标并销毁自己的窗口。
            unsafe {
                let data = NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: state.hwnd,
                    uID: TRAY_ID,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                let _ = DestroyWindow(state.hwnd);
                if let Some(icon) = state.icon {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }

    /// 按系统 DPI 取小图标尺寸，从 exe 资源加载托盘图标；ICO 里有 16–48 各档，系统挑最接近的一帧。
    fn load_tray_icon() -> Option<HICON> {
        // SAFETY：从本进程模块加载图标资源，返回的句柄由 `State` 持有，drop 时销毁。
        unsafe {
            let dpi = GetDpiForSystem();
            let width = GetSystemMetricsForDpi(SM_CXSMICON, dpi);
            let height = GetSystemMetricsForDpi(SM_CYSMICON, dpi);
            let instance = GetModuleHandleW(None).ok()?;
            match LoadImageW(
                Some(instance.into()),
                PCWSTR(TRAY_ICON_RESOURCE as usize as *const u16),
                IMAGE_ICON,
                width,
                height,
                LR_DEFAULTCOLOR,
            ) {
                Ok(handle) => Some(HICON(handle.0)),
                Err(error) => {
                    log::warn!("loading tray icon resource: {error}");
                    None
                }
            }
        }
    }

    /// 按当前状态添加托盘图标。
    fn add_icon() {
        STATE.with_borrow(|state| {
            let Some(state) = state else {
                return;
            };
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: state.hwnd,
                uID: TRAY_ID,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_TRAY,
                ..Default::default()
            };
            // SAFETY：资源图标由 `State` 持有；加载失败时退回系统自带的共享图标。
            data.hIcon = match state.icon {
                Some(icon) => icon,
                None => unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default(),
            };
            let tip: Vec<u16> = state.labels.tooltip.encode_utf16().collect();
            let len = tip.len().min(data.szTip.len() - 1);
            data.szTip[..len].copy_from_slice(&tip[..len]);
            // SAFETY：`data` 是完整初始化的本地结构。
            if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
                log::warn!("Shell_NotifyIconW(NIM_ADD) failed");
            }
        });
    }

    fn send(command: TrayCommand) {
        STATE.with_borrow(|state| {
            if let Some(state) = state {
                state.sender.unbounded_send(command).ok();
            }
        });
    }

    /// 在鼠标处弹出右键菜单，返回选中的项。
    fn show_menu(hwnd: HWND) -> Option<TrayCommand> {
        let labels = STATE.with_borrow(|state| state.as_ref().map(|state| state.labels.clone()))?;
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
        let (show, new_tab, quit) = (
            wide(&labels.show),
            wide(&labels.new_tab),
            wide(&labels.quit),
        );

        // SAFETY：菜单在本函数内创建并销毁；字符串缓冲在调用期间有效。
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, PCWSTR(show.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, MENU_NEW_TAB, PCWSTR(new_tab.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, PCWSTR(quit.as_ptr()));

            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            // 不先设为前台窗口的话，点菜单外面菜单不会消失（见 TrackPopupMenu 的文档）。
            let _ = SetForegroundWindow(hwnd);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            match chosen.0 as usize {
                MENU_SHOW => Some(TrayCommand::Show),
                MENU_NEW_TAB => Some(TrayCommand::NewTab),
                MENU_QUIT => Some(TrayCommand::Quit),
                _ => None,
            }
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_TRAY {
            match (lparam.0 as u32) & 0xffff {
                WM_LBUTTONUP => send(TrayCommand::Show),
                WM_RBUTTONUP => {
                    if let Some(command) = show_menu(hwnd) {
                        send(command);
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }

        let taskbar_created = STATE.with_borrow(|state| state.as_ref().map(|s| s.taskbar_created));
        if taskbar_created == Some(message) {
            add_icon();
            return LRESULT(0);
        }
        // SAFETY：其它消息交给系统默认处理。
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    pub(super) use crate::window_ops::windows_ops::hwnd;

    // 用异步版本：同步的 ShowWindow 会当场把 WM_SIZE 等消息送进 gpui 的窗口过程，而调用方正在 App 的更新里，
    // gpui 借不到 App，这些消息就丢了。
    pub(super) fn hide(hwnd: HWND) {
        // SAFETY：隐藏自己的窗口。
        unsafe {
            let _ = ShowWindowAsync(hwnd, SW_HIDE);
        }
    }

    pub(super) fn show(hwnd: HWND) {
        // SAFETY：显示自己的窗口。最小化的用 SW_RESTORE 还原；隐藏的用 SW_SHOW，保持隐藏前的最大化状态。
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            } else if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_SHOW);
            }
        }
    }
}
