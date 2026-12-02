# telly setup, WINDOWS ONLY (telly itself is Win32: window handling, global hotkey, SendInput). Run from the repo:  .\setup.ps1            installs whatever is missing (safe to re-run)
#                                    .\setup.ps1 -Check     only reports what is missing or broken
#                                    .\setup.ps1 -BgTimeApk C:\path\bgtime.apk   also installs bgtime into the emulator
# Every step is "test, then fix": a step that already passes is skipped.
param([switch]$Check, [string]$BgTimeApk)
if ($env:OS -ne 'Windows_NT') { Write-Error 'telly runs on Windows only (Win32 windows, hotkeys and input).'; exit 1 }
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # Invoke-WebRequest is 10x slower with the progress bar

$Repo    = $PSScriptRoot
$Sdk     = "$env:LOCALAPPDATA\Android\Sdk"   # telly looks here (src/main.rs, sdk())
$Adb     = "$Sdk\platform-tools\adb.exe"
$Emu     = "$Sdk\emulator\emulator.exe"
$Image   = 'system-images;android-34;android-tv;x86'
$Avd     = "$env:USERPROFILE\.android\avd\tv.avd"  # AVD name "tv", serial emulator-5554: both hardcoded in telly
$Serial  = 'emulator-5554'
$Scrcpy  = '5.0.1'
$Exe     = "$Repo\target\release\telly.exe"
$Startup = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup\telly.lnk"
$Cargo   = "$env:USERPROFILE\.cargo\bin\cargo.exe"

function Java {
    foreach ($j in @("$env:ProgramFiles\Android\Android Studio\jbr") + (Get-ChildItem "$env:ProgramFiles\Microsoft\jdk-*" -ErrorAction SilentlyContinue | ForEach-Object FullName)) {
        if (Test-Path "$j\bin\java.exe") { return $j }
    }
}
function SdkTool($name) { $env:JAVA_HOME = Java; "$Sdk\cmdline-tools\latest\bin\$name.bat" }
function Winget($id, $extra) { winget install -e --id $id --accept-source-agreements --accept-package-agreements @extra }
function Running { (& $Adb -s $Serial shell getprop sys.boot_completed 2>$null) -eq '1' }

function Set-Ini($file, $values) {
    $text = Get-Content $file -Raw
    foreach ($k in $values.Keys) {
        $line = "$k = $($values[$k])"
        if ($text -match "(?m)^$([regex]::Escape($k))\s*=.*$") { $text = $text -replace "(?m)^$([regex]::Escape($k))\s*=.*$", $line }
        else { $text = $text.TrimEnd() + "`r`n$line`r`n" }
    }
    [IO.File]::WriteAllText($file, $text)
}

$steps = @(
    @{ Name = 'C++ build tools (MSVC, for Rust)'
       Test = { $vs = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"; (Test-Path $vs) -and (& $vs -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath) }
       Fix  = { Winget Microsoft.VisualStudio.2022.BuildTools @('--override', '--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive --wait') } }
    @{ Name = 'Rust'
       Test = { Test-Path $Cargo }
       Fix  = { Winget Rustlang.Rustup } }
    @{ Name = 'Java (for the Android SDK tools)'
       Test = { Java }
       Fix  = { Winget Microsoft.OpenJDK.17 } }
    @{ Name = 'Android SDK command-line tools'
       Test = { Test-Path "$Sdk\cmdline-tools\latest\bin\sdkmanager.bat" }
       Fix  = {
           $zip = "$env:TEMP\cmdline-tools.zip"; $tmp = "$env:TEMP\cmdline-tools-x"
           Invoke-WebRequest 'https://dl.google.com/android/repository/commandlinetools-win-13114758_latest.zip' -OutFile $zip
           Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
           Expand-Archive $zip $tmp
           New-Item -ItemType Directory -Force "$Sdk\cmdline-tools" | Out-Null
           Move-Item "$tmp\cmdline-tools" "$Sdk\cmdline-tools\latest" } }
    @{ Name = "Android emulator, adb and the Android TV 14 image"
       Test = { (Test-Path $Adb) -and (Test-Path $Emu) -and (Test-Path "$Sdk\system-images\android-34\android-tv\x86") }
       Fix  = {
           $sm = SdkTool sdkmanager
           ("y`n" * 30) | & $sm --licenses | Out-Null
           & $sm platform-tools emulator $Image } }
    @{ Name = 'CPU virtualization for the emulator'
       Test = { (& $Emu -accel-check 2>&1 | Out-String) -match 'usable' }
       Fix  = { Write-Warning "Turn on virtualization (VT-x / SVM) in the BIOS, then in an admin PowerShell run:`n  Enable-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform`nand reboot. Check: $Emu -accel-check" } }
    @{ Name = 'AVD "tv"'
       Test = { Test-Path "$Avd\config.ini" }
       Fix  = {
           'no' | & (SdkTool avdmanager) create avd -n tv -k $Image -d tv_1080p
           # What telly was tuned on: a 1080p TV with a d-pad, drawn on the PC's GPU, booting from its quick-boot snapshot.
           Set-Ini "$Avd\config.ini" @{ 'hw.ramSize' = 4096; 'hw.cpu.ncore' = [Math]::Min(6, [Environment]::ProcessorCount - 2)
               'hw.gpu.enabled' = 'yes'; 'hw.gpu.mode' = 'host'; 'hw.dPad' = 'yes'; 'hw.keyboard' = 'no'; 'hw.audioOutput' = 'yes'
               'hw.lcd.width' = 1920; 'hw.lcd.height' = 1080; 'hw.lcd.density' = 320; 'fastboot.forceFastBoot' = 'yes'; 'showDeviceFrame' = 'no' } } }
    @{ Name = "scrcpy $Scrcpy (carries bgtime's sound)"
       Test = { Test-Path "$Repo\scrcpy\scrcpy.exe" }
       Fix  = {
           $zip = "$env:TEMP\scrcpy.zip"; $tmp = "$env:TEMP\scrcpy-x"
           Invoke-WebRequest "https://github.com/Genymobile/scrcpy/releases/download/v$Scrcpy/scrcpy-win64-v$Scrcpy.zip" -OutFile $zip
           Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
           Expand-Archive $zip $tmp
           Move-Item (Get-ChildItem $tmp -Directory)[0].FullName "$Repo\scrcpy" } }
    @{ Name = 'telly.exe built'
       Test = { Test-Path $Exe }
       # The scrcpy path is compiled in from this folder: build it where it will stay.
       Fix  = { Push-Location $Repo; try { & $Cargo build --release } finally { Pop-Location } } }
    @{ Name = 'Starts with Windows (hidden until Home)'
       Test = { (Test-Path $Startup) -and ((New-Object -ComObject WScript.Shell).CreateShortcut($Startup).TargetPath -eq $Exe) }
       Fix  = { $s = (New-Object -ComObject WScript.Shell).CreateShortcut($Startup); $s.TargetPath = $Exe; $s.Arguments = '--hidden'; $s.WorkingDirectory = $Repo; $s.Save() } }
    @{ Name = 'bgtime installed and signed in (quick-boot snapshot saved)'
       Test = { Test-Path "$Avd\snapshots\default_boot" }
       Fix  = {
           # Booted here WITHOUT -no-snapshot-save (telly uses it), so this state becomes the one every later boot resumes from.
           if (-not (Running)) {
               Start-Process $Emu -ArgumentList '-avd', 'tv', '-gpu', 'host', '-feature', '-HardwareDecoder', '-no-boot-anim'
               Write-Host 'Booting the emulator (first boot takes a few minutes)...'
               while (-not (Running)) { Start-Sleep 3 }
           }
           if ($BgTimeApk) { & $Adb -s $Serial install -r $BgTimeApk }
           # Only bgtime should ever show: the TV launcher, YouTube, the screensaver etc. are switched off.
           Get-Content "$Repo\emulator-disabled.txt" | Where-Object { $_ } | ForEach-Object { & $Adb -s $Serial shell pm disable-user --user 0 $_ 2>$null | Out-Null }
           & $Adb -s $Serial shell monkey -p bg.mytv.android -c android.intent.category.LEANBACK_LAUNCHER 1 | Out-Null
           Read-Host "In the emulator window: install bgtime if it isn't (Play Store, or re-run with -BgTimeApk) and sign in. Press Enter when done"
           & $Adb -s $Serial emu avd snapshot save default_boot
           & $Adb -s $Serial emu kill } }
    @{ Name = 'H96 remote paired over Bluetooth'
       Test = { Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | Where-Object InstanceId -match '2B54' }
       Fix  = { Write-Warning 'Pair it in Settings > Bluetooth & devices > Add device with the remote in pairing mode.' } }
)

$failed = 0
foreach ($s in $steps) {
    if (& $s.Test) { Write-Host "[ok]   $($s.Name)" -ForegroundColor Green; continue }
    if ($Check) { Write-Host "[MISS] $($s.Name)" -ForegroundColor Red; $failed++; continue }
    Write-Host "[fix]  $($s.Name)" -ForegroundColor Yellow
    & $s.Fix
    if (& $s.Test) { Write-Host "[ok]   $($s.Name)" -ForegroundColor Green } else { Write-Host "[FAIL] $($s.Name)" -ForegroundColor Red; $failed++ }
}

if (Get-Process couch-potato -ErrorAction SilentlyContinue) { Write-Warning 'couch-potato.exe is running: it reads the same remote, so presses land twice. telly closes it on start.' }
Write-Host "`nLog: $env:TEMP\telly.log"
if ($failed) { Write-Host "$failed step(s) need attention. See README.md > Troubleshooting." -ForegroundColor Red; exit 1 }
Write-Host 'All set. Start it with:' $Exe
