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

/// Parses a display or dash-separated hotkey string (e.g. `"⌥Space"`, `"⌃`"`,
/// `"ctrl-alt-space"`) into `(macOS virtual key code, Carbon modifier mask)`.
pub fn parse_global_hotkey(spec: &str) -> Option<(u32, u32)> {
    const CMD_KEY: u32 = 1 << 8;
    const SHIFT_KEY: u32 = 1 << 9;
    const OPTION_KEY: u32 = 1 << 11;
    const CONTROL_KEY: u32 = 1 << 12;

    let raw = spec.trim();
    if raw.is_empty() {
        return None;
    }
    let mut mods = 0u32;
    let mut rest = raw;

    // Support compact macOS glyph prefixes (`⌃⌥⇧⌘`).
    loop {
        if let Some(next) = rest.strip_prefix('⌘') {
            mods |= CMD_KEY;
            rest = next;
        } else if let Some(next) = rest.strip_prefix('⌥') {
            mods |= OPTION_KEY;
            rest = next;
        } else if let Some(next) = rest.strip_prefix('⌃') {
            mods |= CONTROL_KEY;
            rest = next;
        } else if let Some(next) = rest.strip_prefix('⇧') {
            mods |= SHIFT_KEY;
            rest = next;
        } else {
            break;
        }
    }

    // Also support dash/plus-separated tokens (`ctrl-alt-space`, `cmd+shift+t`).
    let mut key_token = rest.trim();
    if rest.contains('-') || rest.contains('+') {
        let parts: Vec<&str> = rest
            .split(['-', '+'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if let Some((last, prefix)) = parts.split_last() {
            key_token = last;
            for p in prefix {
                match p.to_ascii_lowercase().as_str() {
                    "cmd" | "command" | "secondary" | "meta" | "super" => mods |= CMD_KEY,
                    "alt" | "option" | "opt" => mods |= OPTION_KEY,
                    "ctrl" | "control" => mods |= CONTROL_KEY,
                    "shift" => mods |= SHIFT_KEY,
                    _ => return None,
                }
            }
        }
    }

    if mods == 0 {
        // Require at least one modifier for global hotkeys.
        return None;
    }

    let key_code = match key_token.to_ascii_lowercase().as_str() {
        "space" | " " => 0x31,
        "`" | "~" | "grave" | "backtick" => 0x32,
        "return" | "enter" | "↩" => 0x24,
        "tab" | "⇥" => 0x30,
        "escape" | "esc" => 0x35,
        "a" => 0x00,
        "b" => 0x0b,
        "c" => 0x08,
        "d" => 0x02,
        "e" => 0x0e,
        "f" => 0x03,
        "g" => 0x05,
        "h" => 0x04,
        "i" => 0x22,
        "j" => 0x26,
        "k" => 0x28,
        "l" => 0x25,
        "m" => 0x2e,
        "n" => 0x2d,
        "o" => 0x1f,
        "p" => 0x23,
        "q" => 0x0c,
        "r" => 0x0f,
        "s" => 0x01,
        "t" => 0x11,
        "u" => 0x20,
        "v" => 0x09,
        "w" => 0x0d,
        "x" => 0x07,
        "y" => 0x10,
        "z" => 0x06,
        "0" => 0x1d,
        "1" => 0x12,
        "2" => 0x13,
        "3" => 0x14,
        "4" => 0x15,
        "5" => 0x17,
        "6" => 0x16,
        "7" => 0x1a,
        "8" => 0x1c,
        "9" => 0x19,
        "f1" => 0x7a,
        "f2" => 0x78,
        "f3" => 0x63,
        "f4" => 0x76,
        "f5" => 0x60,
        "f6" => 0x61,
        "f7" => 0x62,
        "f8" => 0x64,
        "f9" => 0x65,
        "f10" => 0x6d,
        "f11" => 0x67,
        "f12" => 0x6f,
        _ => return None,
    };
    Some((key_code, mods))
}

#[cfg(target_os = "macos")]
pub fn register_global_hotkey(spec: &str, tx: async_channel::Sender<()>) -> Result<bool, String> {
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTypeSpec {
        event_class: u32,
        event_kind: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    type EventHandlerProc =
        extern "C" fn(next: *mut c_void, event: *mut c_void, user_data: *mut c_void) -> i32;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        fn InstallEventHandler(
            target: *mut c_void,
            handler: EventHandlerProc,
            num_types: u32,
            list: *const EventTypeSpec,
            user_data: *mut c_void,
            out_ref: *mut *mut c_void,
        ) -> i32;
        fn RegisterEventHotKey(
            hot_key_code: u32,
            hot_key_modifiers: u32,
            hot_key_id: EventHotKeyID,
            target: *mut c_void,
            options: u32,
            out_ref: *mut *mut c_void,
        ) -> i32;
        fn UnregisterEventHotKey(hot_key_ref: *mut c_void) -> i32;
    }

    const EVENT_CLASS_KEYBOARD: u32 = 0x6b65_7962; // 'keyb'
    const EVENT_HOTKEY_PRESSED: u32 = 5;
    const HOTKEY_SIGNATURE: u32 = 0x5054_5253; // 'PTRS'
    const HOTKEY_ID: u32 = 1;

    static HOTKEY_TX: OnceLock<Mutex<Option<async_channel::Sender<()>>>> = OnceLock::new();
    static HANDLER_INSTALLED: OnceLock<bool> = OnceLock::new();
    static ACTIVE_HOTKEY_REF: Mutex<usize> = Mutex::new(0);

    extern "C" fn on_hotkey_event(
        _next: *mut c_void,
        _event: *mut c_void,
        _user_data: *mut c_void,
    ) -> i32 {
        if let Some(mutex) = HOTKEY_TX.get()
            && let Ok(guard) = mutex.try_lock()
            && let Some(sender) = guard.as_ref()
        {
            let _ = sender.try_send(());
        }
        0
    }

    // Always unregister any previous global hotkey first.
    if let Ok(mut active) = ACTIVE_HOTKEY_REF.lock() {
        if *active != 0 {
            unsafe {
                let _ = UnregisterEventHotKey(*active as *mut c_void);
            }
            *active = 0;
        }
    }

    if spec.trim().is_empty() {
        return Ok(false);
    }
    let Some((key_code, mods)) = parse_global_hotkey(spec) else {
        return Err(format!("Unsupported global hotkey: {spec}"));
    };

    if let Ok(mut slot) = HOTKEY_TX.get_or_init(|| Mutex::new(None)).lock() {
        *slot = Some(tx);
    }

    if !*HANDLER_INSTALLED.get_or_init(|| unsafe {
        let spec = EventTypeSpec {
            event_class: EVENT_CLASS_KEYBOARD,
            event_kind: EVENT_HOTKEY_PRESSED,
        };
        let mut handler_ref: *mut c_void = std::ptr::null_mut();
        InstallEventHandler(
            GetApplicationEventTarget(),
            on_hotkey_event,
            1,
            &spec,
            std::ptr::null_mut(),
            &mut handler_ref,
        ) == 0
    }) {
        return Err("Failed to install macOS Carbon hotkey handler".into());
    }

    let mut hk_ref: *mut c_void = std::ptr::null_mut();
    let status = unsafe {
        RegisterEventHotKey(
            key_code,
            mods,
            EventHotKeyID {
                signature: HOTKEY_SIGNATURE,
                id: HOTKEY_ID,
            },
            GetApplicationEventTarget(),
            0,
            &mut hk_ref,
        )
    };
    if status != 0 {
        return Err(format!("RegisterEventHotKey failed (OSStatus {status})"));
    }
    if let Ok(mut active) = ACTIVE_HOTKEY_REF.lock() {
        *active = hk_ref as usize;
    }
    Ok(true)
}

#[cfg(not(target_os = "macos"))]
pub fn register_global_hotkey(_spec: &str, _tx: async_channel::Sender<()>) -> Result<bool, String> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::parse_global_hotkey;

    #[test]
    fn parses_global_hotkey_glyphs_and_names() {
        assert_eq!(parse_global_hotkey("⌥Space"), Some((0x31, 1 << 11)));
        assert_eq!(parse_global_hotkey("⌃`"), Some((0x32, 1 << 12)));
        assert_eq!(
            parse_global_hotkey("ctrl-shift-space"),
            Some((0x31, (1 << 12) | (1 << 9)))
        );
        assert_eq!(parse_global_hotkey("space"), None);
        assert_eq!(parse_global_hotkey(""), None);
    }
}
