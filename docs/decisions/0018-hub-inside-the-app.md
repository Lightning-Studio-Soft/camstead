# "Phone only": the hub inside the app, and no Reolink P2P

Date: 2026-10-11. Status: accepted.
Refines ADR 0012 (how "Just this phone" is built) and changes its remote
viewing and new-camera parts.

## Context

People with cameras and no hub should be able to start from the first screen.
ADR 0012 planned a phone-only mode that talks to the cameras through the hub's
driver crates, plus remote viewing over Reolink's P2P (UID) and new-camera
setup over Bluetooth or a Wi-Fi QR code.

Two things were checked on 2026-10-11:

- **The hub builds for phones unchanged.** `camstead-hub` compiled for
  `aarch64-linux-android` (48 s) and `aarch64-apple-ios` (59 s), including
  its C parts (aws-lc, opus, SQLite).
- **Reolink's terms** (reolink.com/terms-conditions, updated 2024-01-29):
  - They forbid reverse engineering "any portion of Reolink Services", and
    "incorporating any portion of Reolink Services into other applications".
  - They limit the services to personal, non-commercial use.
  - They publish no P2P SDK or partner program.
  - Local control is sanctioned. Reolink publishes its HTTP API, and calls
    Home Assistant's integration (which uses the Baichuan port 9000, as our
    driver does) "officially authorized".

## Decision

1. **"Phone only" runs the real hub inside the app.**
   - `hub/crates/camstead-embed` wraps `camstead-hub` in a C interface:
     start, pairing link, unpair all, stop; JSON strings.
   - The app bundles it through a build hook
     (`app/packages/camstead_hub_native`, built by `tool/build_native.sh`).
   - The app pairs with it like any hub, so every screen works unchanged:
     adding cameras, live view, pan and tilt, the siren, camera settings,
     SD playback and clips.
   - It listens on `127.0.0.1:47443` only. It has no away access and sends
     no push itself (the phone still registers its push key with it, for
     item 3). Its data (camera passwords included) stays in the app's
     private folder. A panic becomes an error (the `embed` profile
     unwinds).
   - It runs while the app does. Phones suspend apps in the background, so
     alerts need item 3.
2. **No Reolink P2P.** Remote viewing through Reolink's servers isn't built
   unless Reolink gives written consent. The same goes
   for the Bluetooth and Wi-Fi QR setup, which would mean capturing the
   Reolink app's private protocol. A new camera gets its Wi-Fi from the
   Reolink app once, or uses Ethernet; then Camstead adds it. *The Wi-Fi
   QR part is superseded by ADR 0030 (2026-10-13): its format is public,
   and the app makes the code itself.*
3. **Our own ways to reach a home without a hub:**
   - **Alerts and snapshots through Camstead cloud.** The camera sends
     them itself (webhook or email, set through its documented HTTP API)
     to a per-camera cloud address, which pushes them to the phone. The
     cloud never holds the camera password (ADR 0012). Alerts are built
     (2026-10-11: Settings → Hub → *Away alerts*, `contracts/alerts.md`):
     - the hub sets the camera's webhook in Away mode only, in one of its
       four slots, and clears it at home;
     - the cloud seals each alert as if from the phone's hub, so the app
       reads it unchanged.

     Snapshots aren't built: a camera's webhook carries no image.
   - **An old Android phone or tablet as the hub** (built 2026-10-11:
     Settings → Hub → *Use as hub*). The same embedded hub restarts in
     "home" mode: on the home network (`0.0.0.0:47443`), with away access
     and alerts like any hub. A foreground service (type *connected
     device*) keeps it running, holds Wi-Fi, multicast and CPU locks, and
     starts it after a reboot or an update; it calls the library through
     JNI, so no Dart has to run. The app links to Android's battery
     settings instead of asking for the exemption (a restricted Play
     permission). iPhones can't keep running in the background, so this is
     Android only.
4. **Moving to a hub later** hands the cameras (and their passwords) to the
   new hub over its API, then erases the phone hub. The library exports
   them in-process (`camstead_hub_export_cameras`); the hub API itself never
   returns a password.
   *Amended 2026-12-09 (a camera that was turned off couldn't move, and the
   app stayed on the same card):* each camera
   moves on its own and, once the new hub has it, leaves the phone hub, so
   none ends up on both; the phone hub is erased once all have moved. Each
   camera goes with what the phone hub stored of it (`moved`,
   `contracts/hub-api.md`), and the new hub keeps it from that without
   connecting first: the phone hub checked the camera when it added it, so the
   model and streams are known. It connects afterwards, as after a restart:
   a camera that's turned off shows offline until it's back, a password
   it no longer takes as refused. A camera that still can't move stays on
   the phone, and the app names it with the hub's reason and offers Try
   again. The move is offered right after pairing and, while cameras
   are still on the phone, any time from the hub's settings (Move cameras, 2026-12-09).
5. **Phone only beside a hub** (2026-12-29). A phone with a hub paired can
   also run cameras itself: another place with no hub. Until then only
   Welcome offered Phone only, which nobody with a hub sees again; Android
   had it behind "No hub yet?" and an iPhone not at all. "Pair another hub"
   is now **Add another home**, with *Pair a hub* and *Phone only*. Phone
   only asks for a name first (every hub starts as "Home"), and Switch home
   marks the one this phone runs. One phone runs one hub, so once it does the
   choice is gone. Going back before a camera is added undoes it, as from
   Welcome. A computer keeps "Use this computer" in Set up a hub: there it
   becomes the home's hub (ADR 0109).

## Consequences

- One code path for every camera feature: the phone hub is the hub.
- The app grows by the library: about 19 MB uncompressed on arm64 (Android
  keeps one per ABI, plus x86_64 for emulators).
- Building the app needs the library built first (`tool/build_native.sh`
  android, or ios on the Mac). Desktop tests run without it, and
  `UnavailablePhoneHub` hides "Phone only" there.
- Without consent from Reolink, a phone-only home can't be watched live
  from away unless it has a hub (or an old phone as one).
