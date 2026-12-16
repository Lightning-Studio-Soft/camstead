# A new camera's Wi-Fi from a QR code (2026-10-13)

ADR 0030. Add camera → **New camera**: scan the camera's sticker (or type its
last 4 characters), type the Wi-Fi, and the app shows the code a
factory-reset Reolink reads through its lens:
`<QR><S>ssid</S><P>password</P><C>code</C></QR>` in ISO-8859-1, as Home
Assistant's Reolink documentation describes. The bytes come from the hub's
Reolink crate (`camstead_reolink::setup`) through the hub library the app
bundles.

**Captured:** `new_camera_qa.sh` on this machine, with the `camstead_api36`
emulator (`emulator-5590`, Android 16, API 36), a debug build of this tree
(Lagoon theme), demo mode, and test values only: the Wi-Fi "Café Test",
password `test-pass-123`, camera code `ID42` (made up). The sticker step's
viewfinder is dark because the emulator has no real camera image.

```bash
nix develop -c docs/qa/2026-10-13-camera-qr/new_camera_qa.sh emulator-5590 <out>
```

It runs `integration_test/new_camera_test.dart`, then decodes the code on
the screenshot with zbar and compares its bytes. Result (`results.txt`):

```text
code shown for camera ID42
journey exit=0
decoded: the documented tags, Latin-1, camera ID42 (56 bytes)
```

`é` decodes as the single byte `0xE9`, so the code is Latin-1 as the camera
expects, not UTF-8.

| # | Screen | File |
|---|---|---|
| 1 | Scan its sticker, or type its last 4 characters | `01_sticker.png` |
| 2 | Your Wi-Fi: name and password | `02_wifi.png` |
| 3 | Show it to the camera: the code and the three steps, then Find it | `03_code.png` |

**On the test camera** (an E1 Pro, factory reset the same day): its
sticker QR holds the UID alone, so the camera code is its last 4
characters. The photo stays in `private/` (gitignored). Whether this camera
joins the Wi-Fi from the code is the next check, with the owner holding
the screen to the lens.
