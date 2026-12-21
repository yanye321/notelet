//! 窗口材质：标题栏与标签栏透出桌面（Mica / 磨砂），编辑区保持不透明。
//!
//! 用 gpui 自带的 `WindowBackgroundAppearance`，不引入别的库：Windows 上 Mica 是 DWM 背板
//! （gpui 只在 build ≥ 22621 上开），磨砂是 accent 亚克力；macOS 上磨砂是 `NSVisualEffectView`。
//! 要透出材质，窗口底下不能再铺不透明的底色：Root 的底色改成透明，纸面只画在标题栏下面的正文区，
//! 标题栏与标签栏改用半透明的底板色。
//!
//! 已知的系统行为：窗口失去焦点时 DWM 把 Mica 画成平涂底色；系统关了「透明效果」时材质不生效，
//! 这里直接按不透明处理。亚克力在窗口缩放后模糊区域不跟着变，缩放后要重设一次。

use gpui_kit::{App, Window, WindowBackgroundAppearance, transparent_black};
use notelet_core::settings::WindowMaterial;

/// 这台机器上实际能用的材质：不支持或系统关了透明效果时为 `None`。
pub(crate) fn effective(material: WindowMaterial) -> WindowMaterial {
    #[cfg(target_os = "windows")]
    {
        if material == WindowMaterial::None || !windows_dwm::transparency_enabled() {
            return WindowMaterial::None;
        }
        let build = windows_dwm::build();
        let supported = match material {
            WindowMaterial::Mica => build >= windows_dwm::BUILD_MICA,
            WindowMaterial::Frosted => build >= windows_dwm::BUILD_FROSTED,
            WindowMaterial::None => true,
        };
        if supported {
            material
        } else {
            WindowMaterial::None
        }
    }
    #[cfg(target_os = "macos")]
    {
        // macOS 没有 Mica，只有毛玻璃。
        match material {
            WindowMaterial::Mica => WindowMaterial::None,
            other => other,
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = material;
        WindowMaterial::None
    }
}

/// 这个系统上能选的材质，设置页的下拉框用。
pub(crate) fn choices() -> &'static [WindowMaterial] {
    if cfg!(target_os = "windows") {
        &[
            WindowMaterial::None,
            WindowMaterial::Mica,
            WindowMaterial::Frosted,
        ]
    } else {
        &[WindowMaterial::None, WindowMaterial::Frosted]
    }
}

/// 给窗口套上材质（`material` 是 [`effective`] 之后的）。`dark` 是应用当前的亮暗，
/// Windows 上 DWM 画材质时的深浅色要跟它一致，而不是跟系统。
pub(crate) fn apply(material: WindowMaterial, dark: bool, window: &mut Window, cx: &mut App) {
    let appearance = match material {
        WindowMaterial::None => WindowBackgroundAppearance::Opaque,
        WindowMaterial::Mica => WindowBackgroundAppearance::MicaBackdrop,
        WindowMaterial::Frosted => WindowBackgroundAppearance::Blurred,
    };
    window.set_background_appearance(appearance);

    let translucent = material != WindowMaterial::None;
    gpui_kit::base::Root::update(window, cx, |root, _, cx| {
        use gpui_kit::Styled as _;
        root.style().background = translucent.then(|| transparent_black().into());
        cx.notify();
    });

    #[cfg(target_os = "windows")]
    if let Some(hwnd) = crate::window_ops::windows_ops::hwnd(window) {
        windows_dwm::set_dark_mode(hwnd, dark);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = dark;
}

/// 亚克力在窗口缩放后要重设，模糊区域才跟上新的大小。
pub(crate) fn refresh_after_resize(material: WindowMaterial, window: &mut Window) {
    if material == WindowMaterial::Frosted && cfg!(target_os = "windows") {
        window.set_background_appearance(WindowBackgroundAppearance::Blurred);
    }
}

/// 标题栏与标签栏的底板色在材质下的不透明度。
pub(crate) fn chrome_opacity(material: WindowMaterial, dark: bool) -> f32 {
    match material {
        WindowMaterial::None => 1.,
        // Mica 自己带一层系统的底色，只留一点配色的色调。
        WindowMaterial::Mica => 0.3,
        // 亚克力在浅色下发灰，多铺一层底板色压住。
        WindowMaterial::Frosted if dark => 0.45,
        WindowMaterial::Frosted => 0.6,
    }
}

#[cfg(target_os = "windows")]
mod windows_dwm {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows::core::BOOL;
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

    /// gpui 只在这个版本（Windows 11 22H2）及以后开 Mica。
    pub(super) const BUILD_MICA: u32 = 22621;
    /// accent 亚克力从 Windows 10 1809 起可用。
    pub(super) const BUILD_FROSTED: u32 = 17763;

    /// 系统版本号；读不到时为 0，按不支持处理。
    pub(super) fn build() -> u32 {
        LOCAL_MACHINE
            .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .and_then(|key| key.get_string("CurrentBuildNumber"))
            .ok()
            .and_then(|build| build.trim().parse().ok())
            .unwrap_or(0)
    }

    /// 系统设置里的「透明效果」；读不到时按开着处理。
    pub(super) fn transparency_enabled() -> bool {
        CURRENT_USER
            .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|key| key.get_u32("EnableTransparency"))
            .ok()
            .is_none_or(|value| value != 0)
    }

    pub(super) fn set_dark_mode(hwnd: HWND, dark: bool) {
        let value = BOOL::from(dark);
        // SAFETY: hwnd 是 gpui 窗口的有效句柄；属性值是一个 BOOL，大小与传入的一致。
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const value).cast(),
                std::mem::size_of::<BOOL>() as u32,
            )
        };
        if let Err(error) = result {
            log::debug!("setting DWM dark mode: {error}");
        }
    }
}
