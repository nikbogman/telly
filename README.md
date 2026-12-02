<div align="center">

<img src="icons/icon.svg" width="88" alt="">

# telly

My laptop's monitor as a media console, run from the couch with a TV remote.

![Rust](https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white)
![Tauri 2](https://img.shields.io/badge/Tauri_2-24C8DB?logo=tauri&logoColor=white)
![Android TV](https://img.shields.io/badge/Android_TV_emulator-3DDC84?logo=android&logoColor=white)
![Windows only](https://img.shields.io/badge/Windows_only-0078D4?logo=windows&logoColor=white)

</div>

I have no smart TV, just a monitor. [couch potato](https://github.com/nikbogman/couch-potato) covers films and series, but [**bgtime.tv**](https://bgtime.tv), the Bulgarian TV service, has no PC app, only an Android TV one, and I want **games** too. telly is one full-screen home for all of them. **Home on the remote always brings it back**, and the remote works in every app, Android ones included.

- **couch potato** opens in its own window, still paired.
- **Android TV apps** run in the emulator with its frame stripped, full screen, drawn on the GPU. You never see Android's home: leave the app and you're back on telly.
- **The H96 remote** is read over HID, since Windows ignores its d-pad, OK and Back. Its keys go to whatever is in front, or into Android as a real TV remote's. YT and NF open couch potato and bgtime directly.
- **Nothing runs out of sight.** Leave an app and it pauses. After 10 minutes idle the emulator shuts down, and the next start resumes signed in, in about 11 s.

Next: games, and controller support in telly itself.

## Install (Windows)

Turn on virtualization in the BIOS, then:

```powershell
git clone https://github.com/nikbogman/telly.git; cd telly
powershell -ExecutionPolicy Bypass -File .\setup.ps1     # optional: -BgTimeApk C:\path\bgtime.apk
```

The script installs whatever is missing and is safe to run again. It also starts telly with Windows. It pauses for the two things only you can do: pair the remote in Bluetooth settings, and sign in to bgtime once.

## If it breaks

Run `.\setup.ps1 -Check` and read `%TEMP%\telly.log`, which logs every remote press and every time an app opens or leaves.

- **bgtime is slow, signed out, or shows Android's home:** delete `%USERPROFILE%\.android\avd\tv.avd\snapshots\default_boot` and run `.\setup.ps1`.
- **bgtime never opens:** `emulator -accel-check` must say "usable". If it doesn't, turn on *Windows Hypervisor Platform*.
- **Presses land twice:** close `couch-potato.exe`. It reads the same remote.
- **A new button:** `cargo run --example probe` prints its code.

Or open Claude Code here and ask: *"Run `.\setup.ps1 -Check`, read `%TEMP%\telly.log` and the code in `src/`, and fix <the problem>."*
