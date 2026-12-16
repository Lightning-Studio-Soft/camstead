# v1 final QA on the Mac (2026-12-05)

A MacBook Air (Apple silicon, macOS 26.6) over SSH, on the final
v1 code. Xcode
27.1, Flutter 3.47.5, Rust 1.98.1, ad hoc signing. The login Keychain is locked for an SSH session and
`screencapture` has no Screen Recording permission there, so the pictures
are the app's own (`SHOT_DIR`, `integration_test/support.dart`). `shots/`
has a selection at 1280 px; the rest (and anything showing a real network)
is kept out of git.

## Results

| Check | Result |
|---|---|
| Hub `cargo fmt --all -- --check` (`mac_cargo.sh`) | clean |
| Hub `cargo clippy --workspace --all-targets -- -D warnings` | clean (1 min) |
| Hub `cargo test --workspace` | **1902 passed, 0 failed, 3 ignored** (227 result lines), 20 m 24 s ([`checks.txt`](checks.txt)) |
| Python driver sample | `Ran 4 tests` OK |
| Release DMG, `desktop.sh macos` → `mac_build.sh`, ad hoc | `camstead-0.1.0-macos-universal.dmg`, 134,624,031 bytes, sha256 `7300c90a…fdc3008`; app and hub library arm64 + x86_64; `hdiutil verify` ok; `codesign --verify --deep --strict` ok (adhoc); Gatekeeper: rejected (as any ad hoc build) |
| DMG contents, Info.plist | Camstead.app, Applications link, LICENSE, LICENSES, NOTICE; Camstead 0.1.0, macOS 12.0+, Utilities, `NSLocalNetworkUsageDescription` "Camstead talks to your hub and cameras on your home network.", no `NSBonjourServices` |
| Installed as a user ([`install_check.sh`](install_check.sh): Safari's quarantine, copied to `~/Applications`, then Open Anyway's effect by `xattr`) | copied; launched with `open`: **held at `_dyld_start`** (RSS 32 KB), behind an unanswered Gatekeeper dialog on the Mac's screen. Stopped by pid |
| `desktop_journey_test -d macos` | **passed** (2 m 37 s) after two test fixes: Local Network explained; hub in 4.8 s, sealed, login item and menu-bar item on; added by address in 3.6 s; live Standard 112 ms, HD 3.7 s; joystick and a preset; 9.6 s clip, plays; 12 events; Away, Home; the phone (played by a Linux machine) asked 202, approved, token 200, snapshot JPEG 200; camera removed; window closed with the hub answering on the LAN, `open` brings it back; cleaned up |
| `desktop_journeys_test -d macos` (`REMOVE`) | **passed** (2 m 47 s) after a test fix: every step, three themes, invite link, Notifications, removal, cleaned up |
| `desktop_hub_smoke_test -d macos` | **passed** (23 s): hub sealed, login item and tray on, a phone asks (202) and is let in (200), window hidden while the hub answers, back, login item off |
| `desktop_v1_tour_test -d macos` (new, `PATTERN=scene`) | **passed** (3 m 18 s), below |
| `desktop_as_hub_test` | not run: it keeps the login Keychain, locked over SSH (as on 2026-12-04); the journeys cover its steps with `MEMORY_SECRETS` |
| iOS NotificationService extension (`tool/test_push_extension.sh`) | **all passed** (the `sound` label reads fine). The extension ignored `caption`, so iPhone alerts had no text where Android shows Cloud AI's description: fixed, **46 checks pass**; the extension type-checks against the iOS SDK |
| `cd app && make check` (Linux) | analyze `No issues found!`; `05:15 +2932: All tests passed!` |

### The v1 features (`desktop_v1_tour_test`)

The desktop app as the hub; the fake ONVIF camera streams three CC0
photos from `camstead-ai/tests/fixtures` (dogs on a beach, a man in a
street, a pickup truck) made into H.264 with ffmpeg here
(`fakes/scene_{main,sub}.h264` on the Mac). Run with
`PATTERN=scene MAC=<user>@<mac> run_journey.sh tour desktop_v1_tour_test.dart --dart-define=MEMORY_SECRETS=true --dart-define=CLEAN_UP=true`.

| Feature | Result | Picture |
|---|---|---|
| Local Network explained before the system asks | "Find your cameras / Your Mac will ask next / Cameras and phones on your Wi-Fi", Continue, Not now; within the copy rules | `02_local_network_explained` |
| "Local network is off" sheet | shows; "Mac blocking it?" appears only when the scan finds nothing (here it found a camera, so the sheet was opened directly). **Its link:** `x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork` opens System Settings at **Privacy & Security's top**, not the Local Network list: macOS 26.6 has no anchor for it (tried 9 names; `Privacy_Camera` and `Privacy_Microphone` do open their pages). Step 2 now says "Privacy & Security" as macOS does | golden `local_network_off` |
| Setup guide, 3 steps | on a computer: Add a camera (ticked), Alerts on your phone, Watch away from home; not shown before the first camera | `10_alerts_sheet` |
| Status line, Home/Away cards | "1 camera watching · Alerts off · Turn on"; I'm home / Alerts off, I'm away / Alerts on; both switch | |
| Alerts sheet | "Know when someone comes / We'll ask your computer first"; Turn on → this Mac refuses (an app started over SSH: no prompt) → Open settings. With "allowed" stood in: the on stage; a computer has no Send test (by design, `alerts_sheet.dart`). The hub's test alert went to 0 devices (no phone with push) | `10_alerts_sheet`, `12_alerts_on` |
| Add camera: Popular and "Get it ready" | Popular list; Tapo, eufy and Wyze sheets open with their steps | |
| AI on this hub | detection, search and captions switched on; all three models downloaded and ready (tier: computer) | `16_ai_on` |
| Detection on the test stream | labels **dog, person, truck** (and "cow" for a dog) on the fake's events | |
| History: sentences and search | "FC-1 saw someone"; search "a dog on a beach" ranks the beach events first, captions "A dog and a man walking on a beach" | `20_history_sentences`, `21_history_search` |
| Live tiles, Controls | Detection, Recording, Controls tiles under the video; Controls opens the joystick in place (a 1280 window has no side column) | `17_live_tiles`, `18_controls` |
| Hub motion zone | switched on, the zone editor over the picture | `22b_motion_zone` |
| Sound alerts | the page with Loud sounds | `23_sound_alerts` |
| Plans | no Cloud AI tab while the cloud's AI is off | `24_plans` |

## Not checked: what needs someone at the Mac

| Item | Why a run over SSH can't | What to do |
|---|---|---|
| Gatekeeper | its dialog waits on the Mac's screen | open the DMG, drag to Applications, open it, System Settings → Privacy & Security → **Open Anyway** |
| Login item | the journeys set and clear it in a debug build; the release app's System Settings → General → Login Items entry and its notice are only seen at the console | after first run as the hub, check Login Items shows Camstead, then quit and log in again |
| Local Network | macOS doesn't ask an app started over SSH | first run as the hub: Continue on "Find your cameras", then **Allow** on macOS' prompt; then turn it off in Privacy & Security → Local Network and check "Mac blocking it?" and the sheet's link |
| Firewall | off on this Mac, so no prompt | turn the firewall on (System Settings → Network → Firewall), start the hub, answer "accept incoming connections" |
| Notifications | refused for the SSH-started debug app with no prompt | in the installed app: Turn on in the status line, Allow, check the line says Alerts on |

## Fixed

| Where | Fix |
|---|---|
| iPhone | iOS alerts show the event's caption (Cloud AI's, else the hub's), like Android's; Swift tests |
| QA | desktop tests use Welcome's Get started and answer the OS prompt sheet (`startThisComputer`) |
| App | "Local network is off": "Privacy & Security" as macOS names it; comment says where the link lands; widget test, golden |
| QA | the Mac journey pushes Add camera and opens Controls for PTZ |
| QA | `desktop_v1_tour_test` and these scripts |
| QA | `desktop_journeys_test` on a Mac: first run's Add camera, Controls, `MEMORY_SECRETS`, `CLEAN_UP` |
## Seen, not fixed in this run

1. The status line says "Alerts off" (this computer's notifications) right
   above "I'm away · Alerts on" (the home's mode): two meanings of the same
   words side by side.
2. Plans lists "Local AI: detection, search" under Cloud Unlimited 30, but
   local AI is free on every hub (ADR 0113): reads as a paid feature.
3. History's tile for an ongoing recording has no picture (grey with a film
   icon) while its events have them.
4. Add camera's Done pops nothing when Add camera is the only page (opened
   with `go`, as a deep link would).
5. The hub's AI called one of the CC0 dogs a cow.
