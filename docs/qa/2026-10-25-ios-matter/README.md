# Matter on iPhone through Apple's MatterSupport (ADR 0102)

Run on 2026-10-25 on the build Mac. No camera and no
Matter device was touched, and nothing was commissioned. The owner's
`~/dev/camstead`, the shared "Camstead QA" Simulator and the owner's
iPhone were left alone. The final runs follow the owner's "Hub only on
iPhone now": the iPhone app's own hub has no Matter.

| | |
|---|---|
| Mac | mac-dev, macOS 26.6, Xcode 27.1 (27A9275), Flutter 3.47.5 (fvm), Rust 1.98.1; the MacBook's lid closed (no live view needed) |
| Copy | `~/dev/camstead-matter-ios`: this branch's tracked and new files under `app/`, `contracts/` and `hub/` (`rsync -rlpc --files-from`, CocoaPods' files left to `pod install` there; files deleted on main removed by hand) |
| Hub library | built there from this branch with `tool/build_native.sh ios` (profile `embed`, `CARGO_INCREMENTAL=0`), without Matter (below) |
| Simulator | "Camstead Matter QA" (EA210130-2994-4FE5-869E-4FE85E328C22), iPhone 17, iOS 27.0, made for this run; light theme (Lagoon), default text size |
| Build | debug, run by `flutter test` through `tool/capture_shots.sh` (`simctl` screenshots); signed for the Simulator by Xcode (team `365XF65394`) |

## What ran

1. **The extension's hand-off:** `tool/test_matter_extension.sh` checks it
   against `contracts/fixtures/matter/` and
   `fixtures/hub/add_camera_request_matter.json`: 61 checks, all passed,
   again after the rebase. It covers:
   - setup codes and their discriminators (the spec's test device, its
     QR texts);
   - `_matterc._udp` TXT matching;
   - the target the app writes;
   - every outcome the extension writes;
   - the add against a fake hub: the addresses in order, one add, no
     replay after a lost answer, pending when nothing answers, the
     hub's errors;
   - the pin as the app computes it;
   - which URL errors mean nothing was sent.
2. **A Simulator build with signing off:** `xcodebuild … -sdk
   iphonesimulator CODE_SIGNING_ALLOWED=NO build` succeeded, before and
   after the rebase.
   - `Runner.app/PlugIns/CamsteadMatter.appex` has bundle id
     `com.mycamstead.app.Matter`, `MinimumOSVersion` 16.1, extension
     point `com.apple.matter.support.extension.device-setup` and
     principal class `CamsteadMatter.MatterRequestHandler`.
   - Runner loads MatterSupport with `LC_LOAD_WEAK_DYLIB`; the extension
     loads it with `LC_LOAD_DYLIB`.
   - Runner's Info.plist lists `_matter._tcp`, `_matterc._udp` and
     `_matterd._udp`.
3. **The iOS hub library without Matter** (`ios-arm64` and
   `ios-sim-arm64`, `LC_BUILD_VERSION` iOS and iOS Simulator, minimum
   15.0):
   - `nm -gU` lists 13 `camstead_*` functions, the same 13 as build 22's.
   - `strings` finds no `camstead_matter` or `camstead-matter`, and no
     rs-matter source path (build 22's library had 9 and 101).
   - The only "rs-matter" left is twice in the embedded preset
     catalog's Matter entry (its notes and a source link). The hub drops
     that entry at run time, because it has no `matter` driver.
   - `cargo tree -p camstead-embed --target aarch64-apple-ios -i
     rs-matter` says "nothing to print", and no `camstead-matter`
     package is in that tree. nix 0.31 is still there through
     object_store, without `net` (`hub/vendor/README.md`).
4. **The journey** (`integration_test/matter_apple_test.dart`, 2 passed,
   [results.txt](results.txt)):
   - **Phone only:** the channel says `supported`. Add camera → Other
     camera → Matter is still listed: the app puts it back, since the
     hub inside the app has none. Its step says "Matter needs a hub on
     iPhone", with no code field and no button.
   - **Apple's sheet for a paired hub**, made-up values at a TEST-NET
     address (192.0.2.1), so nothing could be reached. The channel's
     `pair` wrote the hand-off item to `365XF65394.com.mycamstead.shared`
     (securityd's log) and called `perform()`.
     - `homed` asked SpringBoard for Apple's sheet. HomeUIService failed
       to start ("invalidated due to view service initialization
       failure"), and `homed` ended the setup with `HMErrorDomain` 23.
     - `perform()` threw `com.apple.MatterSupport` 1, and the item was
       deleted.
     - The screen didn't change: frame 2 is byte for byte frame 1.
   - **Demo mode:** "Pair with Apple". The demo stands in for Apple's
     sheet, and the demo hub added its Matter doorbell.
   - **An earlier run, before that decision** (the hub library
     still had Matter): Phone only showed "Pair with Apple", and Start
     pairing ended the same way, with "Apple's setup stopped. Try again"
     ([before-decision/](before-decision/)).

## Frames

| # | Screen | File |
|---|---|---|
| 1 | Phone only on iPhone: Add camera → Matter, "Matter needs a hub on iPhone" | [01_phone_only_needs_hub.png](01_phone_only_needs_hub.png) |
| 2 | After `perform()` for a paired hub: Apple's sheet didn't start on the Simulator, nothing changed | [02_after_apple_sheet.png](02_after_apple_sheet.png) |
| 3 | Demo mode: "Pair with Apple" | [03_demo_pair_with_apple.png](03_demo_pair_with_apple.png) |
| 4 | Demo mode: the demo hub's Matter doorbell added | [04_demo_added.png](04_demo_added.png) |
| 5 | Before the decision: Phone only's "Pair with Apple" | [before-decision/01_phone_only_pair_with_apple.png](before-decision/01_phone_only_pair_with_apple.png) |
| 6 | Before the decision: after Start pairing, "Apple's setup stopped. Try again" | [before-decision/02_phone_only_after_start_pairing.png](before-decision/02_phone_only_after_start_pairing.png) |

The step's goldens are in `app/test/goldens/goldens/linux/matter_apple*.png`:
Lagoon, Lagoon Night and Sunrise at 1× and 2×. They show the step as it
opens, below iOS 16.1, in Phone only, and after the sheet stopped.

## What didn't run, and needs a real iPhone

- **Apple's sheet itself:** it doesn't start on the Simulator, so the
  extension was never launched there.
- **The onboarding payload's form** (manual code or `MT:`): the
  extension reads both.
- **The extension reaching a paired hub** over its pinned HTTPS, with the
  app's Local Network permission.
- **The extension's Bonjour lookup** of the camera.
- **The window's length** (about 5 minutes per `homed`'s log on Apple's
  forum).
- **A real Matter camera joining Camstead's fabric** after Apple's.
