# v1 on Windows: 2026-12-04

The Windows part of the v1 check: the hub's checks, the desktop app built the way
`.github/workflows/build.yml`'s `desktop-windows` job builds it, its
installer, its tests, the hub inside it, and two journeys in its real
window.

**Result:** everything passes on the final code. Four Windows problems were
found and fixed, each with a test (below). The LAN check passed only because
of a firewall rule this PC already had, so it says nothing about a fresh PC.

## Machine

Windows 11 build 26300.9974, x86_64. Every build and test step checked for
at least 16 GB of free memory first. Tools, all portable, in the run
folders: Rust 1.98.1, Flutter 3.47.5, NASM 3.02 and Inno Setup 7.1.0
(sha256 the workflow's), with VS 2026's build tools. No system setting, firewall rule or install was changed.

## Scripts here

| File | What |
|---|---|
| `ship.sh hub\|app` | `git archive HEAD` to the PC: `hub` (hub, contracts) to `camstead-hub-port\src` with `cargo.cmd` and `hub_checks.ps1`; `app` (app, hub, contracts, site, licences) to `camstead-v1\src` with the `.ps1` files. `PC=<user>@<host>` |
| `hub_checks.ps1` | fmt, clippy `-D warnings`, `cargo test --workspace --no-fail-fast -j 8`, the Python sample driver; each only with 16 GB free; debug info line tables only (full PDBs take over 100 GB) |
| `build_app.ps1` | the workflow's job without secrets: `inno`, `embed` (`--profile embed`, `+crt-static`, `-j 8`), `flutter` (`pub get --enforce-lockfile`, `build windows --release`, `env\prod.example.json`), `iscc` (unsigned, with its sha256), `test` (`flutter test --exclude-tags demo-assets --concurrency 8`) |
| `install_check.ps1` | the 2026-10-27 install check without firewall rules: silent per-user install (`-Dir` anywhere, `{tricky}` = a space and non-ASCII letters), files, shortcut, keys, uninstall entry; `-Embed` runs `embed_run.ps1` on the installed library; silent uninstall and what's left |
| `embed_run.ps1` | the hub inside the app without its window: loads the installed `camstead_embed.dll` (LoadLibraryW, the C functions, UTF-8 JSON) and starts it in home mode on 8443/8555 like "This computer"; pairs over loopback; waits; stops; lists the data folder and its access lists. Cloud URL a closed loopback port |
| `walk.ps1` | one integration journey in the app's real window in the session of whoever is at the PC (a one-off scheduled task, `/IT`); the app window's shots (PrintWindow, DPI-aware); removes what the run left |

```sh
PC=<user>@<host> docs/qa/2026-12-04-v1/windows/ship.sh hub
ssh <user>@<host> 'powershell -NoProfile -ExecutionPolicy Bypass -File %USERPROFILE%\camstead-hub-port\hub_checks.ps1'
PC=<user>@<host> docs/qa/2026-12-04-v1/windows/ship.sh app
ssh <user>@<host> 'powershell -NoProfile -ExecutionPolicy Bypass -File %USERPROFILE%\camstead-v1\build_app.ps1'
ssh <user>@<host> 'cd /d %USERPROFILE%\camstead-v1 && powershell -NoProfile -ExecutionPolicy Bypass -File install_check.ps1 -Setup out\installer\camstead-0.1.0-windows-x86_64-setup.exe -Embed "%USERPROFILE%\camstead-v1\{tricky}\hub" -Seconds 45'
# only with the OK of whoever is at the PC:
ssh <user>@<host> 'schtasks /Create /TN CamsteadWalk /SC ONCE /SD 01/01/2026 /ST 00:00 /IT /F /TR "powershell -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\Users\<user>\camstead-v1\walk.ps1 -Name smoke -Test integration_test\desktop_hub_smoke_test.dart -Defines CLEAN_UP=true,NO_FIREWALL=true" && schtasks /Run /TN CamsteadWalk'
# … then schtasks /Delete /TN CamsteadWalk /F
```

## Results

| # | Check | Result |
|---|---|---|
| 1 | Hub `cargo fmt --all -- --check` | clean (14 s) |
| 2 | Hub `cargo clippy --workspace --all-targets -j 8 -- -D warnings` | clean (234 s) |
| 3 | Hub `cargo test --workspace --no-fail-fast -j 8` | **1,793 passed, 0 failed, 3 ignored** (1,569 s; no hang) |
| 4 | Python sample driver | `Ran 4 tests` OK |
| 5 | Inno Setup 7.1.0, portable | sha256 `0362a383…df2f`, the workflow's |
| 6 | Hub library (`camstead-embed`, `--profile embed`, `+crt-static`) | 453 s, `camstead_embed.dll` 56.3 MB; imports only system DLLs (no VC++ runtime), 13 `camstead_*` exports |
| 7 | `flutter build windows --release` (prod example defines, 0.1.0+23) | 352 s; `camstead.exe` and `camstead_embed.dll` in Release |
| 8 | ISCC | 41 s: `camstead-0.1.0-windows-x86_64-setup.exe`, 36.1 MB, sha256 `80faf681…adb5`, `NotSigned` |
| 9 | `flutter test` (unit and widget, concurrency 8) | before: 2,301 passed, 40 failed. **After the fixes: 2,307 passed, 375 skipped (goldens), 0 failed** (137 s) |
| 10 | Silent per-user install, default folder | pass: asInvoker, no admin mode, 97 files (138.5 MB), Start menu shortcut with its app id and toast activator, camstead:// keys, COM server, uninstall entry, no Run entry |
| 11 | Install into `camstead-v1\data dir Zoë 東京\Camstead` | pass (the shortcut check now reads it with the shell's own reader: WScript's turns non-ANSI letters into "?") |
| 12 | Hub inside the app, no window (`embed_run.ps1`), data in `…\data dir Zoë 東京\hub` | pass: started in 0.5 s, sealed, `lan` Wi-Fi first then WSL's 172.31.192.1; `/v1/hub` 200; paired as owner; `/v1/cameras` 200 with the token; port free after stop |
| 13 | The same with data in `%LOCALAPPDATA%\Camstead App\hub` (the app's own) | pass: `hub.db` and `identity.pk8` with a protected access list, the user's full control only |
| 14 | From a Linux machine: `https://<pc>:8443/v1/hub` during 12 | 5 of 5 answered 200. **Not representative:** the listener was `powershell.exe`, and this PC already has an inbound "Windows PowerShell" allow rule on Public. Its Wi-Fi is Public, and the app's own rule is Private-only, so the app's hub wouldn't be reachable here (2026-11-18 saw every request time out) |
| 15 | Silent uninstall | pass: folder, shortcut, keys, COM server, uninstall entry, Run and Startup entries, notification keys gone; the user's data kept by design (`%LOCALAPPDATA%\Camstead App`, `%APPDATA%\Lightning Studio LLC\Camstead`) |
| 16 | Journey in the window: `desktop_hub_smoke_test.dart` (`CLEAN_UP`, `NO_FIREWALL`) | pass (32 s after the build): hub library loads; This computer makes it the hub (home, sealed, Wi-Fi address first); tray shown, login item on; a phone asks at `<pc>:8443` (202), is approved, its token works (200); the window closes, the hub still answers (200); the window comes back; login item off at the end |
| 17 | Journey in the window: `desktop_shots_test.dart` (demo, lagoon) | pass: Welcome, pair by link, cameras beside live view, a clip playing (Media Foundation, 0:04 of 0:12), Settings, Hub, Notifications; 8 shots of the window, 2240×1400 |
| 18 | Left behind | nothing running (`camstead`, `flutter_tester`, `dart`, `cargo`: none); no "Camstead hub" firewall rules; the debug runs' camstead:// keys, settings and notification keys removed; scheduled task deleted |

## Fixed (each with a test)

| Where | What |
|---|---|
| App | **Settings → Hub's Firewall row said Allowed while phones couldn't get in.** The rules are `profile=private` and Windows often puts home Wi-Fi on Public. The row now says "Only on a Private network" (`desktop_copy_test.dart`, golden `desktop_hub_settings_this_computer`) |
| Tests | **38 golden files failed to load in `flutter test` on Windows** (alchemist has no variant off Linux). They're now one skipped test each off Linux |
| Tests | **Linux keep awake's inhibitor test failed on Windows** (it started `sleep`). Windows starts `ping` |
| Tests | The smoke journey takes `NO_FIREWALL=true` (no UAC prompt on a person's screen, no system-wide rule); `launchApp` takes a `DesktopShell` |

The fourth failure, `stripe_purchases_test.dart` reading `../site/plus/done.html`,
came from the shipped sources (no `site/`); `ship.sh app` sends it now.

## Windows-specific checks

- **Paths with spaces and non-ASCII names:** the installer, the hub
  library's load (LoadLibraryW) and the hub's data folder all work from
  `data dir Zoë 東京` (rows 11, 12). The code passes paths as UTF-16 (the
  runner) or UTF-8 JSON into a `PathBuf` (`camstead-embed`); `desktopHubDir`
  reads `LOCALAPPDATA`. The app's own window wasn't started from that folder.
- **`%LOCALAPPDATA%`:** the desktop hub's data is
  `%LOCALAPPDATA%\Camstead App\hub`, owner-only (row 13), kept on uninstall.
- **The firewall prompt:** "This computer" calls `allowIncoming`, which asks
  Windows for `cmd.exe /c netsh …` as administrator. The UAC prompt names
  **"Windows Command Processor", Microsoft Windows**, not Camstead, and the
  app shows nothing first to say why. (A Camstead-named prompt would need the
  app to elevate itself, which shows "Unknown publisher" until it's signed.)
  Not changed. The Private-network note is now in the app
  (above) and was already in the hub's README.
- **Long paths:** the longest installed path is 143 characters (148 in the
  test folder). The runner has no `longPathAware` manifest, and its
  `GetModuleFileNameW` buffers are `MAX_PATH`: installed in a folder over 260
  characters, the app wouldn't register camstead:// links or the Run entry.
  Not reachable from the default folder; not fixed. The hub's own file
  access is Rust std (long paths handled).
- **SmartScreen:** the installer is unsigned. It came by scp (no Mark of the
  Web), so SmartScreen wasn't shown. A browser download will get "Windows
  protected your PC" with "Unknown publisher" until the installer is signed
  (the workflow signs when `WINDOWS_CERT_PFX_BASE64` is set).

## Not fixed

- The hub's log gets a rustls `WARN … Illegal SNI extension: ignoring IP
  address presented as hostname` on every connection from the app (Dart sends
  the IP as SNI): 15 of the desktop hub's 40 log lines in the smoke run. Any
  OS.
- While "This computer" restarts the hub in home mode, the app logs one
  `[ws] connect failed` and a 5 s `[hub-zone] no hub time`; it recovers by
  itself.
- `allowIncoming` first deletes every rule named "Camstead hub", including
  another copy's (the uninstaller deletes only its own program's).
- `flutter test -d windows` left the shots run's app process running after
  the test ended; `walk.ps1` stopped it by PID.
