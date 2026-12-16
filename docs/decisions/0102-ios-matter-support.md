# Matter on iPhone: pairing through Apple's MatterSupport

Date: 2026-10-25. Status: accepted (pair through Apple's framework on iPhone;
Matter needs a hub there until the Matter code is CSA-certified). Verified on
the Mac (Simulator builds, the extension's Swift tests, the iOS hub library
without Matter) and with Dart tests. Not yet tried on a real iPhone or with a
real Matter camera. Amends ADR 0063 on iOS only: Android and the hubs keep the
typed or scanned code.

## Context

- **App Store Review Guideline 2.5.17** (read 2026-10-25): "Apps that
  support Matter must use Apple's support framework for Matter to
  initiate pairing. In addition, if you choose to use any Matter
  software component in your app other than the Matter SDK provided by
  Apple, the software component must be certified by the Connectivity
  Standards Alliance for the platform it runs on."
- **Before this:** the iPhone app paired Matter cameras with Camstead's
  own code. Add camera → Matter took a typed or scanned setup code. A
  paired hub then commissioned with it, or the hub inside the app (Phone
  only) did, both with rs-matter (ADR 0063).
- **Apple's MatterSupport framework** (iOS 16.1+; developer.apple.com
  `mattersupport`, read 2026-10-25):
  - **`MatterAddDeviceRequest(topology:)`** and **`perform()`** (async
    throws) show the system sheet. The topology is the ecosystem's name
    and its homes (`Topology(ecosystemName:homes:)`,
    `Home(displayName:)`): one home means no home picker.
  - **`setupPayload`** passes a code and skips Apple's scanner. It
    needs `com.apple.developer.matter.allow-setup-payload`, which Apple
    names for devices without a Matter QR code, for moving a device to
    Apple Home, and for apps with their own scanner.
  - **`isSupported`** exists from iOS 17.
  - **The sheet** scans the code, or lists accessories already paired
    with another ecosystem and kept in Settings → General → Matter
    Accessories. It checks attestation and puts the device on Wi-Fi or
    Thread. It pairs the device to the system commissioner, then opens a
    commissioning window on it.
  - Then it starts the app's **Matter extension**
    (`com.apple.matter.support.extension.device-setup`, its principal
    class a `MatterAddDeviceExtensionRequestHandler`), in a process of
    its own.
- **The extension's callbacks**, in order:
  - `validateDeviceCredential(_:)` runs first, after Apple's own
    attestation, and throwing shows a warning.
  - `selectWiFiNetwork(from:)` and `selectThreadNetwork(from:)` can
    return `.defaultSystemNetwork`.
  - `rooms(in:)`: an empty list shows no room picker.
  - `commissionDevice(in:onboardingPayload:commissioningID:)` receives
    "the onboarding payload … that you need to use to commission the
    device". Apple's sample says to return "when it finished pairing the
    accessory with your application. Returning from this method
    indicates … that the pairing process is completed", and the sheet
    then says it's done. Xcode's template: "commission the device with
    your Matter stack".
  - `configureDevice(named:in:)` comes last, with the name chosen in the
    sheet.
- **The window:** Apple documents no length. `homed`'s log in Apple's
  forum (thread 781444) reads "Request to open the pairing window with
  PIN for a duration of 300": 5 minutes.
- **Whether the app is alive under the sheet:** Apple documents nothing.
  Espressif's RainMaker bridge says its app's runtime keeps calling its
  cloud "while MatterSupport UI may still be visible".
- **What other ecosystems' extensions do:**
  - Home Assistant's iOS app sends the payload to its server over the
    server's own connection (`matter/commission` with `code`) and returns
    when the server has commissioned. Its extension shares an App Group
    and a keychain group with the app, and has no Matter entitlement.
  - Google's Home APIs for iOS forward it to Google's hub from the
    extension (`HomeMatterCommissioner(appGroup:)`).
  - Espressif RainMaker saves it to an App Group and returns at once. Its
    app commissions after `perform()` returns.
  - Eve pairs through HomeKit, with no fabric of its own, so it has no
    such extension.
- **Local network:** extensions share their app's Local Network
  permission, and `NSLocalNetworkUsageDescription` and `NSBonjourServices`
  go in the app's Info.plist (TN3179). Sending multicast from BSD
  sockets on iOS needs the managed
  `com.apple.developer.networking.multicast` entitlement. The hub's
  Matter discovery sends legacy unicast mDNS queries to 224.0.0.251.
  Bonjour through Apple's APIs needs no such entitlement.

## Decision

1. **On iOS, Add camera → Matter is "Pair with Apple".** The step shows a
   headline, one line and "Start pairing", which calls
   `MatterAddDeviceRequest.perform()` through `camstead/matter`
   (`ios/Runner/MatterPairing.swift`). The topology is ecosystem
   "Camstead" with one home, the hub's name.
   - No `setupPayload` is passed, so the code field and Camstead's
     scanner are gone on iOS and `allow-setup-payload` isn't needed.
   - Below iOS 16.1, or where iOS 17's `isSupported` is false, the step
     says so in one line, with no button.
   - MatterSupport is weak-linked, so the app still starts on iOS 15.
   - Android is unchanged.
2. **A Matter extension, `ios/Matter`** (target `CamsteadMatter`, bundle
   id `com.mycamstead.app.Matter`, iOS 16.1).
   - **Its callbacks:**
     - It accepts Apple's attestation, as the hub checks no DCL either
       (ADR 0063).
     - It returns the system's Wi-Fi and Thread networks.
     - It returns no rooms.
     - In `configureDevice` it keeps the name, which the app gives the
       camera.
   - **In `commissionDevice`** it reads the hub to reach from the shared
     keychain group (item 4). It looks for the camera's
     `_matterc._udp` record on the phone's network, by the payload's
     discriminator, for up to 4 s. Then it sends the hub the ADR 0063
     add (`POST /v1/cameras`, preset `matter`, `matterCode`, `host` when
     found, the device token).
   - **It returns once the hub has answered**, so Apple's sheet says done
     only when the camera is in Camstead's fabric.
   - **Each address is tried with `GET /v1/hub` first.** The add is sent
     once, at the first address that answers, and never again after a
     lost answer (`unknown`), because it may have run.
3. **How the payload reaches the hub:**
   - **A paired hub:** directly from the extension, over the hub's
     pinned HTTPS (`HubLink`: no root CA, only the pin from pairing).
     The extension tries the hub's home-network and VPN addresses in
     the app's order.
   - **Phone only, the hub inside the app (built, off until
     certification; item 7):** the same call, to `https://127.0.0.1:47443`,
     the app's own process. That process should stay in the foreground,
     inactive, under Apple's sheet. Espressif's bridge relies on this;
     Apple doesn't document it. `matterTargetFor` still gives loopback for
     the phone's own hub, so nothing changes in the extension when Matter
     returns there.
   - **The fallback, a hand-off:** when no address answers (nothing was
     sent: refused, or no TLS answer within 3 s, as from a suspended
     process), the extension leaves the code as `pending` and returns.
     The app adds the camera through its own link when `perform()`
     returns (`AddCameraCubit.submitSetupCode`). For a paired hub that
     link can be the relocated or remote route; in Phone only it would
     restart its hub if it must.
   - **Why a direct call, loopback included, before a hand-off:** Apple's
     contract is that `commissionDevice` returns when pairing is
     finished, and the window lasts about 5 minutes. Commissioning
     inside the call meets the contract and leaves the whole window to
     the hub. The hand-off (Espressif's way) shows "done" before the
     camera is in Camstead's fabric, and the sheet's closing steps eat
     into the window. Apple doesn't promise the app runs under the
     sheet, so the hand-off is kept for when it doesn't.
4. **The hand-off store is a keychain access group,
   `$(AppIdentifierPrefix)com.mycamstead.shared`**, in both targets'
   entitlements, named in each Info.plist as `CamsteadMatterGroup`. It
   holds two items, `camstead.matter` / `target` and `result`
   (`contracts/fixtures/matter/ios_target.json` and
   `ios_results.json`).
   - **Who writes them:** the app writes the target (the hub's URLs, pin
     and device token) just before `perform()`. The extension writes the
     result (`added` with the hub's Camera, `pending` with the code,
     `failed`, `unknown`).
   - **Their lifetime:** the app deletes both when `perform()` returns,
     and again at launch for a flow it didn't see end.
   - **Their protection:** both are `WhenUnlockedThisDeviceOnly`, never
     synced, and readable only by Camstead's app and its Matter
     extension. Nothing secret is logged: the extension logs the
     outcome's kind and the hub's error code only.
   - **No App Group:** everything shared is secret, and the keychain
     encrypts it and needs no portal step. The profiles already allow
     `365XF65394.*`.
5. **The hub is unchanged.** The commissioning id isn't sent: it means
   nothing to the hub, and the add's request and answers are ADR 0063's.
6. **Demo mode** never opens Apple's sheet, because there's no hub to
   reach. Its stand-in hands the demo hub the spec's test code.
7. **No Matter in the iPhone app's own hub (decided 2026-10-25), until
   rs-matter is CSA-certified.**
   - **Why:** 2.5.17's second sentence wants any Matter component in an
     iOS app, other than Apple's SDK, CSA-certified for that platform.
     rs-matter 0.4.1 isn't certified, and the hub inside the app (Phone
     only) commissions with it inside the app. Builds 20 to 22 carry it.
     Apple's sheet, item 1, meets only the first sentence.
     - A paired hub (Linux, Docker, the add-on, macOS, Windows) runs
       rs-matter on its own machine, outside the app, so it's unaffected.
     - Android isn't under Apple's guideline and keeps Matter in Phone
       only.
   - **The options weighed:**
     - (a) ship as is and risk review;
     - (b) leave Matter out of the iOS library;
     - (c) commission with Apple's Matter.framework (MTRDeviceController)
       inside the app. That's large, and whether Matter.framework has
       Matter 1.5's camera clusters (WebRTC Transport Provider, Camera AV
       Stream Management) is unverified.

     Chosen: (b) now, with certification later.
   - **The iOS library:** `camstead-matter` is a
     `cfg(not(target_os = "ios"))` dependency of `camstead-embed` and
     `camstead-hub`, and both factory lists carry the same cfg. No iOS
     build compiles rs-matter.
     - The hub's catalog offers a driver's preset only where the hub has
       the driver, so the Matter preset leaves the iPhone's own hub by
       itself.
     - `hub/vendor/nix`, which exists for rs-matter on iOS, stays for
       when Matter returns there.
   - **The app on iOS:**
     - Phone only (`AddCameraCubit.phoneHub`) puts Matter back in the
       brand list, from the app's copy of the catalog, so that the owner
       finds it. Its step says "Matter needs a hub on iPhone", with no
       button, and asks Apple nothing.
     - A paired hub pairs through Apple's sheet, items 1 to 5.

## Consequences

- **Phone only on iPhone has no Matter** until certification. A camera
  added there by builds 20 to 22 has no driver any more. The hub skips
  it at start (`load_all`: "no driver for this brand"), and its record
  stays in the store, so it comes back when Matter does. Meanwhile the
  owner can add it to a hub through Apple's sheet. Matter was new in those builds.
- **The extension finds the camera itself** (Bonjour) and sends its
  address. When Matter returns to the hub inside the app, that hub won't
  need to send multicast, which needs Apple's managed
  `com.apple.developer.networking.multicast` entitlement. Unverified on a
  device.
- **The extension needs the device token** of an owner or admin. It's in
  the shared group only while the sheet is up.
- **A claimed camera** (`409 claimed`, homes.md §3) comes back as a
  failure without the claim sheet. Matter cameras carry no claim yet.
- **Release:**
  - The ipa now holds three bundles: Runner, NotificationService and
    CamsteadMatter. `tool/ios_release.sh` exports the extension with
    "Camstead Matter App Store" and checks the count.
  - The App ID and profile were made on 2026-10-25, with no capabilities beyond the keychain group.
- **Only a real iPhone with a real Matter camera can show:**
  - Apple's sheet itself;
  - the payload's exact form;
  - the extension reaching a paired hub, and whether the app's loopback
    port would answer under the sheet (for after certification);
  - the extension's Local Network access;
  - the window's length;
  - the Bonjour lookup;
  - the hub's commissioning after Apple's.

  On the Mac's Simulator (`docs/qa/2026-10-25-ios-matter/`), `perform()`
  reached `homed`, but Apple's sheet failed to start there
  (`com.apple.MatterSupport` 1), so the extension never ran.
