# A new camera's Wi-Fi over Bluetooth (2026-10-13)

ADR 0031. Some Reolink cameras (the test E1 Pro / E330) take their Wi-Fi
over Bluetooth at first setup, not a QR code. Add camera → New camera scans
the sticker, takes the Wi-Fi, and provisions over Bluetooth; the QR code
(ADR 0030) stays as the fallback.

## How it's verified

The handshake needs no camera to prove correct: the protocol crate
reproduces the published test vectors exactly.

- **Protocol** (`camstead-reolink-ble`), against
  `cmolson/reolink-provisioning`'s TESTVECTORS.md (MIT):
  `cargo test -p camstead-reolink-ble` — the ECDH shared secret, the
  PBKDF2 key and IV, the full encrypted Wi-Fi command bytes
  (`4a0000000ab7d1ff…`), the advertised name, and the hello.
- **FFI** (`camstead-embed`): `cargo test -p camstead-embed reolink_ble_ffi`.
- **The app**: `NewCameraCubit` and the `ReolinkBleProvisioning`
  orchestrator over a fake `BleTransport`
  (`app/test/features/cameras/new_camera_test.dart`,
  `reolink_ble_test.dart`): the write order (hello → client auth → Wi-Fi
  command), the stages, and each outcome (sent, not found, Bluetooth off,
  denied). The password never enters the state.
- **Screens**: goldens `new_camera_sticker`, `new_camera_wifi`,
  `new_camera_wifi_detected`, `new_camera_wifi_denied`,
  `new_camera_ble_rejected`, `new_camera_joining`, `new_camera_join_failed`,
  `new_camera_provisioning`, `new_camera_code` (Lagoon, Lagoon Night,
  Sunrise, 1× and 2×).
- `make check`: hub 413 tests, app 1067 tests, both analyze clean.

**Captured:** no device. `01`–`07` are the
Lagoon 1× crops of those goldens (demo render; no radio, no camera). The
Wi-Fi name is read by network_info_plus, which returns nothing on
emulators: `new_camera_test.dart` covers it with a fake, and the real read
is on the phone.

| # | Screen | File |
|---|---|---|
| 1 | Setting up over Bluetooth (the handshake running) | `01_provisioning.png` |
| 2 | Your Wi-Fi (the QR-only state; with a scanned UID the button is "Set up" over Bluetooth) | `02_wifi.png` |
| 3 | Your Wi-Fi with the phone's network filled in ("Change" to type another) | `03_wifi_detected.png` |
| 4 | Your Wi-Fi when location wasn't allowed ("Detect Wi-Fi" asks again) | `04_wifi_denied.png` |
| 5 | Bluetooth: the camera refused the Wi-Fi ("Check the password") | `05_ble_rejected.png` |
| 6 | Joining your Wi-Fi: looking for it through the hub, then adding it | `06_joining.png` |
| 7 | It didn't show up ("Look again", "Edit Wi-Fi") | `07_join_failed.png` |


## After the first try on the phone (build 6)

The camera never joined, and Add camera said "Can't reach your hub" in
Phone only. Fixed (STATUS, 2026-10-13):

- `reolink_ble_test.dart`: the orchestrator waits for the camera's answer
  and reads it (joined, refused, a dropped link, silence, a stray message
  first), cuts writes to the MTU, and reads a hello in two messages.
- `new_camera_test.dart`, group `joining`: waits until it shows up and adds
  it, leaves cameras already added and other brands alone, keeps looking
  past one that refuses the factory login, hands a claimed one to Add
  camera, says when it doesn't show up or the hub doesn't answer, and stops
  on back. Two routed journeys: Bluetooth through to the camera handed
  back, and "Find it" after the QR waiting instead of going back.
- `remote_repository_test.dart`: the hub inside the app is restarted when
  its port went dead, and the request runs again.

## Not yet checked

The real Bluetooth run (scanning for, connecting to and provisioning the
owner's reset E1 Pro) needs the camera and the phone, since there's no BLE
radio in CI. Reading the phone's Wi-Fi name needs a real phone too. Steps
for the owner: reset the camera, then Add camera → New camera, scan its
sticker, allow location (the Wi-Fi name fills itself in), type the
password, and keep the camera close while it provisions. Logs:
`adb logcat -s flutter` (tags `reolink-ble`, `phone-wifi`).
