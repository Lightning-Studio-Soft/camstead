# A new camera's Wi-Fi over Bluetooth

## Context

ADR 0030 added new-camera Wi-Fi setup by a QR code shown to the lens. The test
E1 Pro (E330) ignored it: that model, like several newer Reolink cameras,
takes its Wi-Fi over Bluetooth LE at first setup, not a QR. The Reolink app's
"scan the sticker" only identifies the camera; it then hands the Wi-Fi over
BLE. Phase 2d (research §8) wanted Bluetooth setup "where the model supports
it".

The BLE protocol is public: `cmolson/reolink-provisioning` (MIT, derived
from Reolink's firmware, not the app) documents it with test vectors. It's
standard crypto — ECDH P-256, PBKDF2-HMAC-SHA256, AES-128-CFB — and uses no
Reolink account or cloud, so it fits rule 2 (cameras never leave the LAN).
This work stays clear of Reolink's app.

## Decision

1. **A separate, isolated crate** `camstead-reolink-ble` holds the protocol
   only: TLV framing, the handshake, key derivation and the encrypted Wi-Fi
   command. It's a clean Rust implementation, verified against the MIT
   project's published test vectors (its unit tests reproduce the vector
   bytes exactly), attributed in `NOTICE`. Kept apart so this
   reverse-engineered, vendor-specific integration is separable — the
   pattern for future ones.
2. **The crypto is in the hub** (rule, ADR 0017), reached through
   `camstead-embed` (`camstead_reolink_ble_name/hello/provision`); no hub
   runs. The phone does only the BLE transport.
3. **The app** (`features/cameras/provisioning`): `ReolinkBleProvisioning`
   orchestrates scan → connect → the MTU → hello (with the negotiated MTU)
   → the camera's reply (it may come in several messages) → client auth →
   the encrypted Wi-Fi command, every write cut to the MTU, over a
   `BleTransport` interface. Then it **waits for the camera's answer** (up
   to 45 s, as the reference client does) while the camera tries the
   network: hanging up first can stop it (2026-10-13, the first build did,
   and the camera never joined). The answer says joined or refused (a wrong
   password, most often); no answer, or a dropped link after the Wi-Fi,
   may still mean it joined. The transport is the one file that touches
   the radio, so the flow tests without hardware.
4. **The Bluetooth plugin is universal_ble (BSD-3-Clause).**
   flutter_blue_plus 2.x needs a paid commercial licence for a for-profit
   app and isn't OSI-licensed, which fails both our commercial use and going
   open source (ADR 0026). The `BleTransport` interface made the swap a
   one-file change.
5. **New camera** scans the sticker, takes the Wi-Fi, then provisions over
   Bluetooth when a full UID was scanned (its advertised name is
   `Reolink_` + base64(sha256(uid))[:16]); the QR code (ADR 0030) stays as
   the fallback and for QR-only models. Joined or not answering (and after
   the QR, on "Find it"), it **waits on a "Joining your Wi-Fi" step**: the
   hub (this phone's own in Phone only) looks for it every few seconds, and
   the first Reolink not on the hub that takes the factory login (admin, no
   password) is added and handed to Add camera. One that needs a login or
   a choice of channels goes to Add camera's own steps. Permissions:
   Android `BLUETOOTH_SCAN` (`neverForLocation`) and `BLUETOOTH_CONNECT`,
   iOS `NSBluetoothAlwaysUsageDescription`, asked on the New camera screen
   only.
6. **The Wi-Fi password** is only in the encrypted command on the wire and
   in the cubit's transient field; never logged or saved. The camera joins
   with its factory login, and Camstead adds it.

7. **The network fills itself in** from the phone's own Wi-Fi
   (`PhoneWifi`, through network_info_plus, BSD-3-Clause), with "Change" to
   type another. Only the name: neither OS lets an app read a saved Wi-Fi
   password. Reading the name needs location while in use on both (the
   permission is already declared for Home and Away; asked on this step,
   with the name field and "Detect Wi-Fi" if declined) and, on iOS, the
   "Access Wi-Fi Information" capability
   (`com.apple.developer.networking.wifi-info`), so the App Store profile
   is remade with it.

## Consequences

- No Reolink-app step remains for a reset Reolink camera: BLE models set up
  over Bluetooth, QR models by the lens code, and anything with a LAN port
  over Ethernet.
- The handshake is proven by vectors; the real BLE run needs a camera (no
  hardware in CI).
- A generated camera password at setup (ADR 0014 §5) is still to build.