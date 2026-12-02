#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod android;
mod remote;

use std::{os::windows::process::CommandExt, process::Command, sync::{atomic::{AtomicBool, Ordering}, Mutex}, thread, time::{Duration, Instant}};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const COUCH_URL: &str = "https://couch-potato.nicola-manoilov.workers.dev";
pub const NO_WINDOW: u32 = 0x0800_0000; // CREATE_NO_WINDOW: adb/emulator don't flash a console

// A full-screen home for the TV: pick couch potato, BG Time (the Android TV app in an emulator) or, later, games.
// It owns the H96 remote: arrows/OK/Back are typed into whatever is in front, Home always comes back here.
fn main() {
    // ponytail: the couch potato desktop app reads the same remote and holds the Home hotkey; while it runs every press lands
    // twice. The launcher opens couch potato itself (same cookies), so the desktop app is closed. Drop this if it's uninstalled.
    let _ = Command::new("taskkill").args(["/IM", "couch-potato.exe", "/F"]).creation_flags(NO_WINDOW).status();

    tauri::Builder::default()
        // A second start shows the running launcher; `telly.exe couch` / `telly.exe bgtime` opens that app instead.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| match args.get(1).map(String::as_str) {
            Some(id @ ("couch" | "bgtime")) => {
                let _ = open(app.clone(), id);
            }
            _ => home(app),
        }))
        .invoke_handler(tauri::generate_handler![launch, desktop])
        .setup(|app| {
            // `--hidden` (the sign-in start) waits out of sight; the remote's Home brings it up.
            if !std::env::args().any(|a| a == "--hidden") {
                home(app.handle());
            }
            remote::start(app.handle().clone());
            let a = app.handle().clone();
            thread::spawn(move || reaper(a));
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Closing couch potato (Alt+F4) hides it, so it opens again instantly; closing the launcher quits.
            tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "couch" => {
                api.prevent_close();
                HID_COUCH.store(true, Ordering::SeqCst);
                let _ = window.hide();
                home(window.app_handle());
            }
            // The launcher closed (Alt+F4): quit. couch potato's hidden window would otherwise keep a process alive with no
            // home screen, which the desktop icon, Home and Power all talk to and nothing comes up.
            tauri::WindowEvent::Destroyed if window.label() == "home" => window.app_handle().exit(0),
            // couch potato's Back on its own home screen hides its window: come back to the launcher, not the desktop.
            tauri::WindowEvent::Focused(false) if window.label() == "couch" && !HID_COUCH.load(Ordering::SeqCst) => {
                let app = window.app_handle().clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(300));
                    if let Some(c) = app.get_webview_window("couch") {
                        if !c.is_visible().unwrap_or(true) {
                            home(&app);
                        }
                    }
                });
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("telly failed to start");
}

/// Nothing keeps playing out of sight: whenever you switch away (Power, Home, another app), couch potato's player pauses (as on
/// its own desktop app's hide) and BG Time goes to the background in Android (its Home), which stops its stream. Opening either
/// again resumes it. `keep` is the app being opened.
pub fn stop_playback(app: &AppHandle, keep: Option<&str>) {
    if keep != Some("couch") {
        if let Some(c) = app.get_webview_window("couch").filter(|c| c.is_visible().unwrap_or(false)) {
            let _ = c.eval("dispatchEvent(new Event('couch-hide'))");
            // Out of sight, so the reaper can close it later. (Two full-screen windows: raising another left it on top.)
            HID_COUCH.store(true, Ordering::SeqCst);
            let _ = c.set_fullscreen(false);
            let _ = c.hide();
            *COUCH_LEFT.lock().unwrap() = Some(Instant::now());
        }
    }
    if keep != Some("bgtime") && WATCHING.load(Ordering::SeqCst) {
        android::key(3); // HOME
    }
}

/// The app last asked for ("home", "couch", "bgtime", "desktop"). BG Time boots on its own thread and only takes the screen
/// if it is still the one wanted when it is ready.
static WANT: Mutex<&str> = Mutex::new("home");

fn want(id: &'static str) {
    *WANT.lock().unwrap() = id;
}

pub fn home(app: &AppHandle) {
    want("home");
    stop_playback(app, None);
    android::hide();
    if let Some(w) = app.get_webview_window("home") {
        remote::front(&w);
        let _ = w.eval("dispatchEvent(new Event('telly-home'))");
    }
}

/// Back on the launcher: out to the desktop.
#[tauri::command]
fn desktop(app: AppHandle) {
    to_desktop(&app);
}

pub fn to_desktop(app: &AppHandle) {
    want("desktop");
    if let Some(w) = app.get_webview_window("home") {
        let _ = w.set_fullscreen(false);
        let _ = w.minimize();
    }
}

#[tauri::command]
async fn launch(app: AppHandle, id: String) -> Result<(), String> {
    open(app, &id)
}

/// Open an app: from a tile on the launcher, or from the remote's app buttons.
pub fn open(app: AppHandle, id: &str) -> Result<(), String> {
    stop_playback(&app, Some(id));
    match id {
        "couch" => {
            want("couch");
            couch(&app)
        }
        "bgtime" => {
            want("bgtime");
            thread::spawn(move || bgtime(app));
            Ok(())
        }
        _ => Err(format!("unknown app {id}")),
    }
}

/// couch potato in its own window, kept alive after the first open. It shares the desktop app's WebView2 profile, so the
/// pairing and cookies carry over.
fn couch(app: &AppHandle) -> Result<(), String> {
    HID_COUCH.store(false, Ordering::SeqCst);
    *COUCH_LEFT.lock().unwrap() = None;
    if let Some(w) = app.get_webview_window("couch") {
        remote::front(&w);
        return Ok(());
    }
    let data = std::env::var("LOCALAPPDATA").map_err(|e| e.to_string())? + "\\dev.couchpotato.tv";
    let w = WebviewWindowBuilder::new(app, "couch", WebviewUrl::External(COUCH_URL.parse().unwrap()))
        .title("couch potato")
        .data_directory(data.into())
        .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required")
        .background_color(tauri::window::Color(11, 12, 14, 255))
        .fullscreen(true)
        .build()
        .map_err(|e| e.to_string())?;
    remote::front(&w);
    Ok(())
}

const AVD: &str = "tv";
/// ponytail: debug log while the remote in BG Time is being sorted out (%TEMP%\telly.log); delete once it works.
pub fn log(msg: impl AsRef<str>) {
    use std::io::Write;
    let path = std::env::temp_dir().join("telly.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000_000).unwrap_or(0);
        let _ = writeln!(f, "{t} {}", msg.as_ref());
    }
}

pub const SERIAL: &str = "emulator-5554";
const BGTIME: &str = "bg.mytv.android";

pub fn sdk(rel: &str) -> String {
    std::env::var("LOCALAPPDATA").unwrap_or_default() + "\\Android\\Sdk\\" + rel
}

fn adb(args: &[&str]) -> String {
    Command::new(sdk("platform-tools\\adb.exe"))
        .args(["-s", SERIAL])
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// BG Time has no PC app, only Android TV. The `tv` emulator (booted once, it stays up) draws Android on the GPU in its own
/// window; that window is stripped of its frame and toolbar and covers the screen, so it looks like a TV app, with vsync and
/// sound in step (no re-encoding, as a screen mirror would). Only BG Time is ever on screen: leaving it hides the window and
/// comes back to the launcher, so Android's own home never shows.
fn bgtime(app: AppHandle) {
    log("bgtime: open");
    // Thaw it if it was frozen (a no-op when running; fails at once when there is no emulator).
    adb(&["emu", "avd", "start"]);
    *FROZEN_SINCE.lock().unwrap() = None;
    if adb(&["shell", "getprop", "sys.boot_completed"]) != "1" {
        let _ = Command::new(sdk("emulator\\emulator.exe"))
            // DirectSound with bigger buffers (64 KB, 50 ms; defaults 16 KB, 10 ms): winaudio and small buffers stuttered.
            // -HardwareDecoder: the host decoder draws green blocks in 1080p streams on the AMD GPU; Android decodes in software.
            .args(["-avd", AVD, "-gpu", "host", "-audio", "dsound", "-feature", "-HardwareDecoder", "-no-boot-anim", "-no-snapshot-save"])
            .env("QEMU_DSOUND_BUFSIZE_OUT", "65536")
            .env("QEMU_DSOUND_LATENCY_MILLIS", "50")
            .creation_flags(NO_WINDOW)
            .spawn();
        // ponytail: polls up to 3 min for a cold boot; a quick boot from the snapshot takes seconds.
        // The window opens while Android boots: hide it as soon as it appears (-qt-hide-window would never create it).
        for _ in 0..900 {
            android::hide();
            if adb(&["shell", "getprop", "sys.boot_completed"]) == "1" {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    // You went somewhere else while it booted: it stays out of sight, frozen and ready (opening BG Time thaws it at once).
    if !wanted() {
        return;
    }
    adb(&["shell", "monkey", "-p", BGTIME, "-c", "android.intent.category.LEANBACK_LAUNCHER", "1"]);
    // The window can take a moment to exist after boot.
    for _ in 0..50 {
        if *WANT.lock().unwrap() != "bgtime" {
            // HOME first, and waited for: BG Time was already started, so its stream stops before the freeze.
            adb(&["shell", "input", "keyevent", "3"]);
            wanted();
            return;
        }
        if android::show() {
            log(format!("bgtime: shown, focus {}", adb(&["shell", "dumpsys", "window", "|", "grep", "mCurrentFocus"])));
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    sound();
    if !WATCHING.swap(true, Ordering::SeqCst) {
        thread::spawn(move || watch(app));
    }
}

/// Still wanted on screen? If not, the emulator is frozen out of sight (as when you leave BG Time), ready to thaw at once.
fn wanted() -> bool {
    if *WANT.lock().unwrap() == "bgtime" {
        return true;
    }
    log("bgtime: ready, left in the background");
    android::hide();
    adb(&["emu", "avd", "stop"]);
    *FROZEN_SINCE.lock().unwrap() = Some(Instant::now());
    false
}

/// BG Time's sound. The emulator's own audio output stutters on Windows however its backend and buffers are set (Android's
/// mixer shows no underruns), so scrcpy carries the sound instead: it captures Android's output (which mutes the emulator's)
/// and plays it through WASAPI with its own jitter buffer, ~50 ms behind, under lip-sync notice. The picture stays in the
/// emulator's window. Started once; scrcpy exits with the emulator, and the next BG Time starts it again.
fn sound() {
    let mut s = SOUND.lock().unwrap();
    if s.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_none()) {
        return;
    }
    *s = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "\\scrcpy\\scrcpy.exe"))
        .args(["-s", SERIAL, "--no-video", "--no-window", "--no-control", "--require-audio", "--audio-buffer=40", "--audio-output-buffer=10"])
        .env("ADB", sdk("platform-tools\\adb.exe")) // one adb server: scrcpy's own adb would restart it
        .creation_flags(NO_WINDOW)
        .spawn()
        .ok();
}

static SOUND: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);
static WATCHING: AtomicBool = AtomicBool::new(false);

/// While BG Time is shown: once Android's focus leaves it (Back at its top screen, or it closed), hide the window and come home.
fn watch(app: AppHandle) {
    let mut away = 0;
    loop {
        thread::sleep(Duration::from_millis(700));
        // The focused app, not window: BG Time's pop-ups (menus, the channel strip) are windows named `PopupWindow:…`.
        // It reads empty for a moment while BG Time starts, and so does a failed adb call: neither means it left.
        let focus = adb(&["shell", "dumpsys", "window", "|", "grep", "mFocusedApp"]);
        if focus.contains(BGTIME) || !focus.contains("ActivityRecord") {
            away = 0;
            continue;
        }
        away += 1;
        if away >= 2 {
            break;
        }
    }
    log("bgtime: left, hiding, freezing");
    WATCHING.store(false, Ordering::SeqCst);
    // Out of sight, Android stops altogether: ~5% of the PC's CPU down to ~0.07%, and Windows trims its RAM by about half.
    // Opening BG Time thaws it in ~140 ms.
    adb(&["emu", "avd", "stop"]);
    *FROZEN_SINCE.lock().unwrap() = Some(Instant::now());
    // Back to the launcher only if BG Time was on screen; after Power (or Home) it left in the background, so stay put.
    let shown = android::in_front();
    android::hide();
    if shown {
        home(&app);
    }
}

static HID_COUCH: AtomicBool = AtomicBool::new(false); // we hid couch potato (not its own Back), so don't come home for it
static COUCH_LEFT: Mutex<Option<Instant>> = Mutex::new(None);
static FROZEN_SINCE: Mutex<Option<Instant>> = Mutex::new(None);
const IDLE: Duration = Duration::from_secs(10 * 60);

/// After 10 minutes unused, give the memory back: shut the frozen emulator down (2.4 GB; the next BG Time starts from its
/// snapshot in ~11 s instead of a 25-30 s boot) and close couch potato's hidden window (its browser processes; reopening loads
/// the page again in a couple of seconds, and couch potato keeps your place itself).
fn reaper(app: AppHandle) {
    loop {
        thread::sleep(Duration::from_secs(30));
        let frozen = FROZEN_SINCE.lock().unwrap().is_some_and(|t| t.elapsed() > IDLE);
        if frozen {
            log("reaper: emulator off");
            adb(&["emu", "kill"]);
            if let Some(mut c) = SOUND.lock().unwrap().take() {
                let _ = c.kill();
            }
            *FROZEN_SINCE.lock().unwrap() = None;
        }
        let couch_idle = COUCH_LEFT.lock().unwrap().is_some_and(|t| t.elapsed() > IDLE);
        if couch_idle {
            if let Some(c) = app.get_webview_window("couch").filter(|c| !c.is_visible().unwrap_or(true)) {
                log("reaper: couch closed");
                let _ = c.destroy();
            }
            *COUCH_LEFT.lock().unwrap() = None;
        }
    }
}

/// PV on the remote: whatever is in front between full screen and a window.
pub fn toggle_fullscreen(app: &AppHandle) {
    if android::in_front() {
        android::toggle_fullscreen();
        return;
    }
    for label in ["couch", "home"] {
        if let Some(w) = app.get_webview_window(label).filter(|w| w.is_focused().unwrap_or(false)) {
            let full = w.is_fullscreen().unwrap_or(false);
            let _ = w.set_fullscreen(!full);
            return;
        }
    }
}
