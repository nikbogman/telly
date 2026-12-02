//! The H96 Bluetooth remote (VID 2B54, PID 1600) on Windows. Its d-pad, OK and Back arrive as consumer-page HID codes
//! that Windows ignores, so they are read from the remote's consumer collection and typed as the keys the app already
//! handles (arrows, Enter, Escape). Home arrives as Browser Home: it is taken as a hotkey, which also stops Windows
//! opening the browser, and brings the launcher back. Volume and mute already work in Windows and are left alone.

use std::{thread, time::{Duration, Instant}};
use tauri::AppHandle;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

const VID: u16 = 0x2B54;
const PID: u16 = 0x1600;
const BACK: u16 = 0x224; // AC Back; the ⌫ button sends it too
const FULLSCREEN: u16 = 0x3D; // PV: full screen on and off for whatever is in front
const POWER: u16 = 0x30; // Windows ignores it; read off the remote on 2026-11-30

/// Consumer-page usage -> key. Read off the remote on 2026-11-29.
fn key_for(usage: u16) -> Option<VIRTUAL_KEY> {
    Some(match usage {
        0x40 | 0x41 => VK_RETURN, // OK (one of the two is OK; the other was an extra press while mapping)
        0x42 => VK_UP,
        0x43 => VK_DOWN,
        0x44 => VK_LEFT,
        0x45 => VK_RIGHT,
        0x9C => VK_PRIOR, // P^: the app jumps a page
        0x9D => VK_NEXT,  // Pv
        _ => return None,
    })
}

pub fn start(app: AppHandle) {
    let a = app.clone();
    thread::spawn(move || hotkey(a));
    // The remote sleeps and reconnects; when it isn't there, look again shortly.
    thread::spawn(move || loop {
        let _ = read(&app);
        thread::sleep(Duration::from_secs(3));
    });
}

fn read(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let api = hidapi::HidApi::new()?;
    let info = api
        .device_list()
        .find(|d| d.vendor_id() == VID && d.product_id() == PID && d.usage_page() == 0x0C)
        .ok_or("remote not connected")?;
    let dev = info.open_device(&api)?;
    let mut buf = [0u8; 16];
    let mut held: Option<(VIRTUAL_KEY, Instant)> = None;
    let mut last_repeat = Instant::now();
    let mut held_android: Option<(u16, Instant)> = None;
    loop {
        // Reports are [report id, usage lo, usage hi, ..]; usage 0 is the release.
        let n = dev.read_timeout(&mut buf, 40)?;
        if n >= 3 {
            if let Some((k, _)) = held.take() {
                send(k, false);
            }
            held_android = None;
            let usage = u16::from_le_bytes([buf[1], buf[2]]);
            if usage != 0 {
                park_cursor();
            }
            crate::log(format!("remote {usage:#x} in_front={}", crate::android::in_front()));
            // BG Time in front: the key goes to Android as a TV remote's.
            if let Some(k) = crate::android::key_for(usage).filter(|_| crate::android::in_front()) {
                crate::android::key(k);
                held_android = Some((k, Instant::now()));
                last_repeat = Instant::now();
            } else if usage == BACK {
                back();
            } else if usage == POWER {
                power(app);
            } else if usage == FULLSCREEN {
                crate::toggle_fullscreen(app);
            } else if let Some(id) = shortcut(usage) {
                let _ = crate::open(app.clone(), id);
            } else if let Some(k) = key_for(usage) {
                send(k, true);
                held = Some((k, Instant::now()));
                last_repeat = Instant::now();
            }
        } else if let Some((k, since)) = held_android {
            // A held d-pad key repeats in Android too (19-22); OK, Back and the rest don't.
            if (19..=22).contains(&k) && since.elapsed() > Duration::from_millis(400) && last_repeat.elapsed() > Duration::from_millis(90) {
                crate::android::key(k);
                last_repeat = Instant::now();
            }
        } else if let Some((k, since)) = held {
            // A held arrow repeats like a keyboard's; OK doesn't.
            if k != VK_RETURN && since.elapsed() > Duration::from_millis(400) && last_repeat.elapsed() > Duration::from_millis(90) {
                send(k, true);
                last_repeat = Instant::now();
            }
        }
    }
}

/// Back is Escape, the app's (and Windows') back. The page decides what it means: an open menu closes first, and only on the
/// home screen with nothing open does it leave for the desktop (it hides this window itself).
fn back() {
    send(VK_ESCAPE, true);
    send(VK_ESCAPE, false);
}

fn hotkey(app: AppHandle) {
    unsafe {
        if RegisterHotKey(None, 1, MOD_NOREPEAT, VK_BROWSER_HOME.0 as u32).is_err() {
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                toggle(&app);
            }
        }
    }
}

/// Home always comes back to the launcher, whatever is in front.
fn toggle(app: &AppHandle) {
    crate::home(app);
}

/// The remote's app buttons open an app from anywhere. PV (0x3D) is full screen; GP (0x3E) is free, for games later.
fn shortcut(usage: u16) -> Option<&'static str> {
    Some(match usage {
        0x56 => "couch",  // YT
        0x3B => "bgtime", // NF
        _ => return None,
    })
}

/// Power: bring the launcher up, or back to the desktop when it is already in front.
fn power(app: &AppHandle) {
    use tauri::Manager;
    crate::stop_playback(app, None);
    let up = app.get_webview_window("home").is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
    if up {
        crate::to_desktop(app);
    } else {
        crate::home(app);
    }
}

/// Bring a window to the front. Windows only lets the process behind the last input take the foreground: an Alt tap makes that us.
pub fn front(w: &tauri::WebviewWindow) {
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_fullscreen(true);
    alt_tap();
    let _ = w.set_focus();
}

/// The remote is in use: the pointer goes to the bottom-right corner, out of the picture. Windows can't hide it over
/// other apps' windows, so this is how it gets out of the way in couch potato and BG Time too. The mouse brings it back.
pub fn park_cursor() {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SetCursorPos, SM_CXSCREEN, SM_CYSCREEN};
    unsafe {
        let _ = SetCursorPos(GetSystemMetrics(SM_CXSCREEN) - 1, GetSystemMetrics(SM_CYSCREEN) - 1);
    }
}

pub fn alt_tap() {
    send(VK_MENU, true);
    send(VK_MENU, false);
}

fn send(vk: VIRTUAL_KEY, down: bool) {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if matches!(vk, VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT | VK_PRIOR | VK_NEXT) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}
