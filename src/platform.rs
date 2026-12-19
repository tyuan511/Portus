use gpui_kit::{
    App, MouseDownEvent, Styled as _, Window, WindowBackgroundAppearance, base::Root,
    transparent_black,
};

pub fn drag_window(event: &MouseDownEvent, window: &mut Window, _: &mut App) {
    if event.click_count == 2 {
        window.zoom_window();
    } else {
        window.start_window_move();
    }
}

pub fn window_background_appearance(opacity: u8) -> WindowBackgroundAppearance {
    if opacity < 100 {
        // Use `Transparent` so GPUI keeps the Metal surface alpha-composited
        // without injecting its broken `BlurredView`; we apply native macOS
        // WindowServer behind-window optical blur directly via SkyLight below.
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

/// Hints the platform allocator to return freed heap pages back to the OS
/// (e.g. after closing tabs, drawers, or leaving Vault pages).
#[cfg(target_os = "macos")]
pub fn reclaim_malloc_memory() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
    }
    unsafe {
        let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

#[cfg(not(target_os = "macos"))]
pub fn reclaim_malloc_memory() {}

#[cfg(target_os = "macos")]
fn set_macos_window_blur_radius(window_number: isize, radius: i32) {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    type CgsMainConnectionIdFn = unsafe extern "C" fn() -> u32;
    type CgsSetWindowBlurFn = unsafe extern "C" fn(u32, u32, i32) -> i32;

    unsafe extern "C" {
        fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }

    const RTLD_LAZY: i32 = 0x1;

    static SYMBOLS: OnceLock<Option<(CgsMainConnectionIdFn, CgsSetWindowBlurFn)>> = OnceLock::new();
    let syms = SYMBOLS.get_or_init(|| unsafe {
        let handle = dlopen(
            c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(),
            RTLD_LAZY,
        );
        if handle.is_null() {
            return None;
        }
        let cid_ptr = dlsym(handle, c"CGSMainConnectionID".as_ptr());
        let blur_ptr = dlsym(handle, c"CGSSetWindowBackgroundBlurRadius".as_ptr());
        if cid_ptr.is_null() || blur_ptr.is_null() {
            return None;
        }
        Some((
            std::mem::transmute::<*mut c_void, CgsMainConnectionIdFn>(cid_ptr),
            std::mem::transmute::<*mut c_void, CgsSetWindowBlurFn>(blur_ptr),
        ))
    });

    if let Some((get_cid, set_blur)) = syms
        && window_number > 0
    {
        unsafe {
            let cid = get_cid();
            let _ = set_blur(cid, window_number as u32, radius);
        }
    }
}

#[cfg(target_os = "macos")]
fn sync_macos_window_vibrancy(window: &Window, opacity: u8, dark: bool) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(native) = view.window() else {
        return;
    };

    // Match the native window's NSAppearance to Portus's active theme so
    // native traffic lights and window chrome follow dark/light mode.
    unsafe {
        if let (Some(ns_string_cls), Some(ns_appearance_cls)) = (
            AnyClass::get(c"NSString"),
            AnyClass::get(c"NSAppearance"),
        ) {
            let name_cstr = if dark {
                c"NSAppearanceNameDarkAqua"
            } else {
                c"NSAppearanceNameAqua"
            };
            let name: *mut AnyObject =
                msg_send![ns_string_cls, stringWithUTF8String: name_cstr.as_ptr()];
            let appearance: *mut AnyObject = if !name.is_null() {
                msg_send![ns_appearance_cls, appearanceNamed: name]
            } else {
                std::ptr::null_mut()
            };
            if !appearance.is_null() {
                let win_obj: &AnyObject = &native;
                let _: () = msg_send![win_obj, setAppearance: appearance];
            }
        }
    }

    // Apply pure behind-window Gaussian glass blur via macOS WindowServer
    // (same mechanism used by Ghostty/Alacritty/Kitty), smoothly ramping blur
    // radius from 100% -> 84% so dragging from 100% to 99% never pops harshly.
    let win_obj: &AnyObject = &native;
    let window_number: isize = unsafe { msg_send![win_obj, windowNumber] };
    let blur_radius = if opacity >= 100 {
        0
    } else {
        let delta = i32::from(100u8.saturating_sub(opacity.clamp(50, 100)));
        ((delta * 30) / 16).clamp(1, 30)
    };
    set_macos_window_blur_radius(window_number, blur_radius);
}

#[cfg(not(target_os = "macos"))]
fn sync_macos_window_vibrancy(_window: &Window, _opacity: u8, _dark: bool) {}

pub fn apply_window_style(window: &Window, opacity: u8, dark: bool, cx: &mut App) {
    // `gpui-component`'s RootPlugin paints an opaque `theme.tokens.background`
    // on the Base `Root` surface unless overridden on `Root`'s own style.
    // Clear it to transparent so `Workspace`'s translucent surfaces and the
    // native macOS glass/vibrancy layers beneath can actually show through.
    if let Some(Some(root)) = window.root::<Root>() {
        root.update(cx, |root, cx| {
            root.style().background = Some(transparent_black().into());
            cx.notify();
        });
    }
    window.set_background_appearance(window_background_appearance(opacity));
    sync_macos_window_vibrancy(window, opacity, dark);
}

#[cfg(target_os = "macos")]
pub fn hide_window(window: &Window) -> bool {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return false;
    };
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(native) = view.window() else {
        return false;
    };
    let win_obj: &AnyObject = &native;
    let nil: *mut AnyObject = std::ptr::null_mut();
    unsafe {
        let _: () = msg_send![win_obj, orderOut: nil];
    }
    true
}

#[cfg(not(target_os = "macos"))]
pub fn hide_window(_window: &Window) -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn show_window(window: &Window) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(native) = view.window() else {
        return;
    };
    let win_obj: &AnyObject = &native;
    let nil: *mut AnyObject = std::ptr::null_mut();
    unsafe {
        let _: () = msg_send![win_obj, makeKeyAndOrderFront: nil];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn show_window(_window: &Window) {}

#[cfg(target_os = "macos")]
pub fn is_window_visible(window: &Window) -> bool {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return false;
    };
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(native) = view.window() else {
        return false;
    };
    let win_obj: &AnyObject = &native;
    unsafe { msg_send![win_obj, isVisible] }
}

#[cfg(not(target_os = "macos"))]
pub fn is_window_visible(_window: &Window) -> bool {
    true
}

#[cfg(target_os = "macos")]
pub fn set_app_icon() {
    // When running from a packaged .app bundle, macOS already loads Portus.icns
    // from Info.plist. Avoid decoding and pinning an extra NSImage in memory.
    if std::env::current_exe()
        .ok()
        .is_some_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
    {
        return;
    }

    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(crate::icons::APP_LOGO_BYTES);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

#[cfg(not(target_os = "macos"))]
pub fn set_app_icon() {}

#[cfg(target_os = "macos")]
pub fn system_beep() {
    unsafe extern "C" {
        fn NSBeep();
    }
    unsafe { NSBeep() };
}

#[cfg(not(target_os = "macos"))]
pub fn system_beep() {}

/// Returns whether Portus is currently the active (foreground) OS application.
#[cfg(target_os = "macos")]
pub fn is_app_active() -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    let Some(mtm) = MainThreadMarker::new() else {
        return true;
    };
    NSApplication::sharedApplication(mtm).isActive()
}

#[cfg(not(target_os = "macos"))]
pub fn is_app_active() -> bool {
    true
}

/// Requests macOS Dock attention (single informational bounce) when Portus is
/// not currently the active foreground application.
#[cfg(target_os = "macos")]
pub fn request_user_attention() {
    use objc2::{MainThreadMarker, msg_send, runtime::AnyObject};
    use objc2_app_kit::NSApplication;

    const NS_INFORMATIONAL_REQUEST: isize = 10;
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    if !app.isActive() {
        let obj: &AnyObject = &app;
        let _: isize = unsafe { msg_send![obj, requestUserAttention: NS_INFORMATIONAL_REQUEST] };
    }
}

#[cfg(not(target_os = "macos"))]
pub fn request_user_attention() {}

/// Sends a non-blocking macOS desktop notification via `osascript` so it works
/// reliably in both `.app` bundles and unsigned `cargo run` dev sessions.
#[cfg(target_os = "macos")]
pub fn send_os_notification(title: &str, body: &str) {
    send_os_notification_inner(title, body, None);
}

#[cfg(target_os = "macos")]
pub fn send_os_notification_with_sound(title: &str, body: &str, sound: &str) {
    send_os_notification_inner(title, body, Some(sound));
}

#[cfg(target_os = "macos")]
fn send_os_notification_inner(title: &str, body: &str, sound: Option<&str>) {
    fn escape_applescript(input: &str) -> String {
        input
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace(['\r', '\n'], " ")
    }
    let title = escape_applescript(title.trim());
    let body = escape_applescript(body.trim());
    if body.is_empty() && title.is_empty() {
        return;
    }
    let mut script = if title.is_empty() {
        format!("display notification \"{body}\" with title \"Portus\"")
    } else {
        format!("display notification \"{body}\" with title \"{title}\"")
    };
    if let Some(sound) = sound.filter(|s| !s.trim().is_empty()) {
        script.push_str(&format!(" sound name \"{}\"", escape_applescript(sound)));
    }
    std::thread::spawn(move || {
        let _ = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .status();
    });
}

#[cfg(not(target_os = "macos"))]
pub fn send_os_notification(_title: &str, _body: &str) {}

#[cfg(not(target_os = "macos"))]
pub fn send_os_notification_with_sound(_title: &str, _body: &str, _sound: &str) {}

/// Opens an `http://`, `https://`, or `mailto:` URL in the user's default app.
pub fn open_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    let allowed = trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("mailto:");
    if !allowed {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .is_ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .is_ok()
    }
}

/// Opens a local file path in the user's editor (`cursor`/`code` when line is
/// specified) or falls back to the OS default file opener.
pub fn open_file_at_location(path: &std::path::Path, line: Option<u32>, column: Option<u32>) -> bool {
    if let Some(line_num) = line {
        let target = match column {
            Some(col) => format!("{}:{}:{}", path.display(), line_num, col),
            None => format!("{}:{}", path.display(), line_num),
        };
        for editor in ["cursor", "code"] {
            if std::process::Command::new(editor)
                .args(["--goto", &target])
                .spawn()
                .is_ok()
            {
                return true;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn().is_ok()
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn()
            .is_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .is_ok()
    }
}

/// Reads an image (PNG or TIFF converted to PNG) from the macOS system
/// pasteboard, returning raw PNG bytes if present.
#[cfg(target_os = "macos")]
pub fn read_clipboard_image_png() -> Option<Vec<u8>> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    const NS_BITMAP_IMAGE_FILE_TYPE_PNG: usize = 4;

    unsafe {
        let pb_cls = AnyClass::get(c"NSPasteboard")?;
        let ns_string_cls = AnyClass::get(c"NSString")?;
        let pb: *mut AnyObject = msg_send![pb_cls, generalPasteboard];
        if pb.is_null() {
            return None;
        }

        let png_type: *mut AnyObject =
            msg_send![ns_string_cls, stringWithUTF8String: c"public.png".as_ptr()];
        let png_data: *mut AnyObject = if !png_type.is_null() {
            msg_send![pb, dataForType: png_type]
        } else {
            std::ptr::null_mut()
        };
        if !png_data.is_null() {
            return nsdata_to_vec(png_data);
        }

        let tiff_type: *mut AnyObject =
            msg_send![ns_string_cls, stringWithUTF8String: c"public.tiff".as_ptr()];
        let tiff_data: *mut AnyObject = if !tiff_type.is_null() {
            msg_send![pb, dataForType: tiff_type]
        } else {
            std::ptr::null_mut()
        };
        if tiff_data.is_null() {
            return None;
        }

        let rep_cls = AnyClass::get(c"NSBitmapImageRep")?;
        let dict_cls = AnyClass::get(c"NSDictionary")?;
        let rep: *mut AnyObject = msg_send![rep_cls, imageRepWithData: tiff_data];
        if rep.is_null() {
            return None;
        }
        let empty_dict: *mut AnyObject = msg_send![dict_cls, dictionary];
        let converted: *mut AnyObject = msg_send![
            rep,
            representationUsingType: NS_BITMAP_IMAGE_FILE_TYPE_PNG,
            properties: empty_dict
        ];
        if converted.is_null() {
            return None;
        }
        nsdata_to_vec(converted)
    }
}

#[cfg(target_os = "macos")]
unsafe fn nsdata_to_vec(data: *mut objc2::runtime::AnyObject) -> Option<Vec<u8>> {
    use objc2::msg_send;
    let len: usize = unsafe { msg_send![data, length] };
    if len == 0 {
        return None;
    }
    let ptr: *const u8 = unsafe { msg_send![data, bytes] };
    if ptr.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    Some(slice.to_vec())
}

#[cfg(not(target_os = "macos"))]
pub fn read_clipboard_image_png() -> Option<Vec<u8>> {
    None
}
