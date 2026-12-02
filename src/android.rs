//! The remote's keys as an Android TV remote's, while BG Time (the emulator's screen) is in front. They go to Android as its
//! own key codes (`cmd input keyevent`, about 11 ms each through a shell kept open), so it gets the keys a real TV remote
//! sends: OK, Back, Menu, channel up/down. (The emulator console's `event send` never reaches this emulator's input, and its
//! virtual keyboard lacks OK, Menu and the channel keys.)

use std::{io::Write, os::windows::process::CommandExt, process::{ChildStdin, Command, Stdio}, sync::Mutex};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Consumer-page usage (read off the remote on 2026-11-30) -> Android keycode.
pub fn key_for(usage: u16) -> Option<u16> {
    Some(match usage {
        0x40 | 0x41 => 23, // OK -> DPAD_CENTER, what a TV remote's OK is
        0x11 => 82,        // the ☰ button -> MENU. Settings (0x8F) is left out: it would open Android's own settings
        0x221 => 84,       // SEARCH
        0x42 => 19,        // DPAD_UP
        0x43 => 20,        // DPAD_DOWN
        0x44 => 21,        // DPAD_LEFT
        0x45 => 22,        // DPAD_RIGHT
        0x224 => 4,        // BACK
        0x9C => 166,       // CHANNEL_UP
        0x9D => 167,       // CHANNEL_DOWN
        _ => return None,
    })
}

fn title(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The emulator's screen ("Android Emulator - tv:5554") and its side toolbar ("Emulator", a window of its own). Matched by
/// walking the top-level windows: FindWindowW by the exact title misses the screen once it has been restyled.
fn emulator() -> (Option<HWND>, Option<HWND>) {
    unsafe extern "system" fn each(h: HWND, all: LPARAM) -> BOOL {
        let all = unsafe { &mut *(all.0 as *mut Vec<(HWND, String, u32)>) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        all.push((h, title(h), pid));
        true.into()
    }
    let mut all: Vec<(HWND, String, u32)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
    }
    let Some(&(screen, _, pid)) = all.iter().find(|(_, t, _)| t.starts_with("Android Emulator")) else { return (None, None) };
    let toolbar = all.iter().find(|(_, t, p)| *p == pid && t == "Emulator").map(|w| w.0);
    (Some(screen), toolbar)
}

/// Is the emulator's screen the window in front?
pub fn in_front() -> bool {
    title(unsafe { GetForegroundWindow() }).starts_with("Android Emulator")
}

/// The emulator's screen, frameless over the whole (primary) screen, in front. False until the window exists.
pub fn show() -> bool {
    unsafe {
        let (Some(h), toolbar) = emulator() else { return false };
        if let Some(t) = toolbar {
            let _ = ShowWindow(t, SW_HIDE);
        }
        let (w, ht) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        SetWindowLongW(h, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as i32);
        let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, w, ht, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        crate::remote::alt_tap();
        let _ = SetForegroundWindow(h);
        let _ = SetCursorPos(w - 1, ht - 1); // out of the picture: a cursor over the window reads as a touch on hover
        true
    }
}

/// Full screen (frameless, as `show` makes it) <-> a normal window two thirds of the screen, centred.
pub fn toggle_fullscreen() {
    let (Some(h), _) = emulator() else { return };
    unsafe {
        if (GetWindowLongW(h, GWL_STYLE) as u32 & WS_POPUP.0) == 0 {
            show();
            return;
        }
        let (w, ht) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        SetWindowLongW(h, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as i32);
        let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), w / 6, ht / 6, w * 2 / 3, ht * 2 / 3, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
    }
}

/// Out of sight (it keeps running, for an instant next open).
pub fn hide() {
    let (screen, toolbar) = emulator();
    for h in [screen, toolbar].into_iter().flatten() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

static SHELL: Mutex<Option<ChildStdin>> = Mutex::new(None);

/// One key press in Android.
pub fn key(code: u16) {
    let line = format!("cmd input keyevent {code}
");
    crate::log(format!("android key {code}"));
    let mut sh = SHELL.lock().unwrap();
    if sh.as_mut().is_some_and(|s| s.write_all(line.as_bytes()).and_then(|_| s.flush()).is_ok()) {
        return;
    }
    // Not open yet, or the emulator restarted: open the shell again.
    *sh = Command::new(crate::sdk("platform-tools\\adb.exe"))
        .args(["-s", crate::SERIAL, "shell"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(crate::NO_WINDOW)
        .spawn()
        .ok()
        .and_then(|c| c.stdin);
    if let Some(s) = sh.as_mut() {
        let _ = s.write_all(line.as_bytes()).and_then(|_| s.flush());
    }
}
