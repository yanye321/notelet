//! gpui 没有提供的几个窗口操作：置顶、按屏幕坐标摆放窗口。用于小窗模式。
//!
//! 调用方通常在 App 的更新里，而 SetWindowPos 会当场把 WM_SIZE 等消息送进 gpui 的窗口过程，gpui 借不到 App，
//! 这些消息就丢了（同一线程上 SWP_ASYNCWINDOWPOS 也是同步的）。所以真正的调用放进前台任务里，
//! 等这次更新结束后再执行。
//!
//! TODO(macOS)：用 NSWindow 的 level 与 setFrame 实现；在那之前置顶不生效，窗口大小用 gpui 的 resize。

use gpui_kit::{App, Bounds, Pixels, Window};

/// 把窗口摆到 `bounds`（逻辑像素、屏幕坐标），并设置是否置顶；`maximize` 时摆好后再最大化。
pub fn place(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    maximize: bool,
    topmost: bool,
    cx: &mut App,
) {
    #[cfg(target_os = "windows")]
    {
        let scale = window.scale_factor();
        if let Some(hwnd) = windows_ops::hwnd(window) {
            cx.foreground_executor()
                .spawn(async move { windows_ops::place(hwnd, bounds, scale, maximize, topmost) })
                .detach();
            return;
        }
    }
    let _ = cx;
    let _ = (maximize, topmost);
    window.resize(bounds.size);
}

/// 只改置顶，不动位置和大小。
pub fn set_topmost(window: &Window, topmost: bool, cx: &mut App) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = windows_ops::hwnd(window) {
        cx.foreground_executor()
            .spawn(async move { windows_ops::set_topmost(hwnd, topmost) })
            .detach();
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (window, topmost, cx);
}

#[cfg(target_os = "windows")]
pub(crate) mod windows_ops {
    use gpui_kit::{Bounds, Pixels, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsZoomed, SET_WINDOW_POS_FLAGS, SW_MAXIMIZE,
        SW_RESTORE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow,
    };

    /// gpui 窗口的 HWND。
    pub(crate) fn hwnd(window: &Window) -> Option<HWND> {
        // gpui 的 `Window` 自己也有一个 `window_handle`，这里要的是 raw-window-handle 的那个。
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    fn insert_after(topmost: bool) -> Option<HWND> {
        Some(if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        })
    }

    pub(super) fn place(
        hwnd: HWND,
        bounds: Bounds<Pixels>,
        scale: f32,
        maximize: bool,
        topmost: bool,
    ) {
        let physical = |value: Pixels| (f32::from(value) * scale).round() as i32;
        // SAFETY：只改自己窗口的位置与层级。
        unsafe {
            // 最大化或最小化着的窗口先还原，否则 SetWindowPos 改的是还原后的位置。这里已在 App 的更新之外，
            // 可以用同步版本，保证先还原、再摆放、最后最大化的顺序。
            if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetWindowPos(
                hwnd,
                insert_after(topmost),
                physical(bounds.origin.x),
                physical(bounds.origin.y),
                physical(bounds.size.width),
                physical(bounds.size.height),
                SET_WINDOW_POS_FLAGS(0),
            );
            if maximize {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
    }

    pub(super) fn set_topmost(hwnd: HWND, topmost: bool) {
        // SAFETY：只改自己窗口的层级。
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                insert_after(topmost),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }
}
