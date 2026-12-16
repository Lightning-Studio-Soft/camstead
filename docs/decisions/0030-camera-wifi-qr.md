# A new camera's Wi-Fi from a QR code

## Context

Phase 2d (research §8) wants a factory-reset camera set up in under two
minutes, typing only the Wi-Fi password: "a Wi-Fi QR shown to the lens, or
Ethernet". ADR 0018 (decision 2) left the QR out, believing its format was
private to Reolink's app, so reproducing it would mean reverse engineering
an app whose terms forbid it. A new camera got its Wi-Fi from the Reolink
app once, or used Ethernet.

The format turned out to be public: Home Assistant's Reolink documentation
describes a self-made QR code (read 2026-10-13). Nothing here comes from
Reolink's app.

- The camera's sticker QR holds just its UID (16 letters and digits).
- The Wi-Fi code, shown to the lens while the camera powers on, is
  `<QR><S>ssid</S><P>password</P><C>code</C></QR>` in ISO-8859-1 (byte
  mode), where `code` is the UID's last 4 characters.
- This work stays clear of Reolink's app.

## Decision

1. **The format lives in the hub's Reolink crate** (ADR 0017):
   `camstead_reolink::setup` reads a sticker scan (`sticker_uid`), takes the
   camera code (`camera_code`) and builds the bytes (`wifi_qr`). It refuses
   what the camera couldn't read, each with a stable code: an empty or
   over-32-byte name, a password over 64, a character outside Latin-1, and
   `<` or `>` (they would end the tags). `&` passes as typed.
2. **The app reaches it through the bundled hub library**
   (`camstead_reolink_wifi_qr`, `contracts/fixtures/setup/reolink_wifi_qr.json`),
   which needs no running hub, so it works before any hub exists.
3. **Add camera → New camera** (Android and iOS): scan the sticker or type
   its last 4 → the Wi-Fi name and password → the code, big, on a light
   ground, with three steps (unplug, hold it 20 cm from the lens, plug in
   and wait a minute) → Find it, which searches the network again. The
   password is only in the code on screen: never logged or saved.
4. **Ethernet stays the other way** for cameras with a LAN port; ADR 0018's
   other limits stand (no Reolink P2P, no Bluetooth setup).

## Consequences

- No Reolink app step remains for Reolink Wi-Fi cameras that read this
  code.
- A camera that ignores the code (one Home Assistant user reports an E1 Pro
  v2 failing with generic Wi-Fi QR generators, which make another format)
  falls back to Ethernet; the test E1 Pro is the first real check.
- The camera joins with its factory login (`admin`, no password). A
  generated password at setup (ADR 0014 §5) is still to build.
