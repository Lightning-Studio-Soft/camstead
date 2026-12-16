# v1 QA on the Mac (2026-12-04)

A MacBook Air (Apple silicon, macOS 26.6), over SSH with its console session locked. Xcode 27.1, Flutter 3.47.5, Rust 1.98.1. Frames are the app's
own (`SHOT_DIR`, `integration_test/support.dart`): `screencapture` gives
black on a locked screen. Only test-pattern screens are in `shots/`;
everything else is kept out of git.

## Results

| Check | Result |
|---|---|
| Hub `cargo fmt --all -- --check` | clean |
| Hub `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| Hub `cargo test --workspace` | **1792 passed, 0 failed, 3 ignored** (218 test binaries), 19 m 50 s |
| Python driver sample | `Ran 4 tests` OK |
| Release DMG, `release/mac_build.sh`, ad hoc | `camstead-0.1.0-macos-universal.dmg`, 91,915,504 bytes, sha256 `7532eb87…4dcb4`; universal (arm64, x86_64); `codesign --verify` passes |
| DMG contents | Camstead.app, Applications link, LICENSE, LICENSES, NOTICE |
| Info.plist | name Camstead, icon AppIcon, 0.1.0, macOS 12.0+, Utilities, `NSLocalNetworkUsageDescription` present, no `NSBonjourServices` |
| Install as a user (DMG with Safari's quarantine, copied to `~/Applications`) | Gatekeeper refuses it, as for any ad hoc app: **not driven further** (below) |
| `desktop_hub_smoke_test -d macos` | passed (19 s): hub on 8443 at home, sealed, login item and menu-bar item on, a phone asked (202) and was let in (200), window hidden while the hub answers, back again |
| `desktop_journey_test -d macos` (new) | **passed** (3 m 12 s), below |
| `desktop_shots_test -d macos` (`SHOT_SKIP_PAIR`) | passed (2 m 35 s), 19 screens in three themes |
| `desktop_as_hub_test -d macos` | not run to the end: it keeps the login Keychain, which is locked for an SSH session (`-25308 User interaction is not allowed`). The journey covers the same steps with `MEMORY_SECRETS`; its Mac crash on close is fixed |
| `desktop_hub_test`, `browser_sign_in_desktop_test`, `stripe_desktop_test` | not run: they need a standalone hub, a local cloud or Stripe; Linux runs them |

### The journey (`desktop_journey_test`)

A test-pattern ONVIF camera (`fake_onvif_camera` on :18145, `pattern_rtsp`)
on the Mac; a Linux machine plays the phone (`phone.py`, the certificate pinned
from the QR link). `run_journey.sh journey desktop_journey_test.dart
--dart-define=MEMORY_SECRETS=true --dart-define=CLEAN_UP=true`.

| Step | Result |
|---|---|
| Welcome → This computer | the hub in 469 ms: 127.0.0.1:8443, home network `<the Mac>:8443`, sealed; login item on, menu-bar item on |
| Add camera by address `<the Mac>:18145` | the port was dropped (fixed); with the port, the hub still says Camera is offline (Open 1). Added by brand (ONVIF) |
| Live Standard, then HD | Standard in ~350 ms, HD in 3.7 s (`06_live_standard`, `07_live_hd`) |
| PTZ | joystick right and left; preset Gate (`08_preset`) |
| Record, play back | 9.6 s clip, 1.8 MB, kept; plays (`09_recording`, `10_clip_playing`) |
| History | 15 events (motion, vehicle) (`11_history`) |
| Away, Home | both (`12_away`) |
| Appearance: Lagoon Night | cameras in the dark theme (`15_cameras_dark`) |
| Pair a phone → asked to join → Approve | phone: 202, token 200, sees FC-1 online, snapshot JPEG 200 (`19_approve`) |
| Remove the camera | gone from the hub; the list kept it (fixed) (`22_cameras_after`) |
| Close the window | hidden; the app runs, the hub answers HTTP 200 on the LAN |
| Open the app again (`open`) | the window is back |
| Clean up | Use as hub off, login item off, hub erased |

## macOS's own prompts

| Prompt | What was seen |
|---|---|
| Local Network (macOS 15+) | Info.plist says "Camstead talks to your hub and cameras on your home network." The prompt itself can't show for an app started over SSH (exempt); untested. The app has no screen for a refused Local Network: cameras would read offline with no hint (Open 2) |
| Firewall | off on this Mac, so no prompt; `allowIncoming` returns true on macOS without asking. Untested with the firewall on |
| Keychain | the hub's key is in the login Keychain. Locked over SSH, setup fails with a PlatformException (`desktop_as_hub_test`); a console user never sees this |
| Notifications | not asked in these journeys (push off in the QA env) |
| Gatekeeper | an ad hoc DMG from Safari: "Not Opened" dialog; after `xattr -dr` the app stays held at `_dyld_start` until the dialog on the locked screen is answered |

## Fixed

| Where | Fix |
|---|---|
| Build | `mac_build.sh`, `desktop.sh`: the Mac's Xcode (`MAC_DEVELOPER_DIR`) and Rust folder (`MAC_HUB_RELEASE_DIR`) can be chosen |
| QA | journeys save the app's own frames (`SHOT_DIR`) |
| App | Add camera dropped a typed port (`192.168.1.20:8000` → `192.168.1.20`) |
| App | the Mac's menu bar had no Edit menu and ⌘W did nothing: Edit (Undo … Select All) and Window → Close |
| App | a camera removed from its settings stayed in the cameras list and open beside it |
| QA | `desktop_as_hub_test` crashed the app closing the window on a Mac (window_manager not initialised) |

## Open after this run

1. **Hub, all platforms:** an address with a port and no brand
   goes to the first probe that says yes. DVRIP's probe only opens a TCP
   connection, so it claims any open port (an ONVIF camera's web port) before
   ONVIF looks, then fails: "Camera is offline" (`cameras.rs`
   `detect_brand`, `camstead-dvrip` `probe`).
2. A refused Local Network permission has no screen or Settings link
   (`system_settings.dart` has app, camera, microphone).
3. Keep awake reads off while the Mac is the hub (the code's default).
4. No `NSBonjourServices` on macOS (iOS lists `_matter`).

**Not checked:** the DMG installed at the Mac's own screen (the "Not Opened"
dialog, Privacy & Security → Open Anyway), then first run, quit and
relaunch, the login item, Local Network's prompt, and the firewall on.
