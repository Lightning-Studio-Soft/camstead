# App lock (phase 2c, ADR 0009 decision 4)

Android emulator, API 36 x86_64 (`camstead_api36_b`, booted `-read-only`),
debug APK from `make apk` (`env/local.json`), demo mode, default theme
(Lagoon, light). Frames captured with `adb exec-out screencap -p` while the
app was driven with `adb shell input` (taps, and `input motionevent` for the
pattern). No camera pictures appear in this flow.

| # | Screen | File |
|---|---|---|
| 1 | Settings: the new App lock row | `01_settings_row.png` |
| 2 | App lock, off | `02_app_lock_off.png` |
| 3 | Choose a PIN (PIN / Pattern on Android) | `03_choose_pin.png` |
| 4 | Confirm the PIN | `04_confirm_pin.png` |
| 5 | Lock on: "Hide in app switcher" comes on, so FLAG_SECURE blanks the capture | `05_flag_secure_capture.png` |
| 6 | App lock, on (switcher hiding turned off for these captures) | `06_app_lock_on.png` |
| 7 | Lock after | `07_lock_after.png` |
| 8 | Back after leaving the app ("Immediately"): the PIN pad | `08_lock_screen_pin.png` |
| 9 | A wrong PIN | `09_wrong_pin.png` |
| 10 | After five wrong PINs: the wait counts down, the pad is off | `10_wait_after_five.png` |
| 11 | Changing the method asks for the current PIN first | `11_verify_current.png` |
| 12 | Pattern, second time | `12_confirm_pattern.png` |
| 13 | Lock screen with a pattern | `13_lock_screen_pattern.png` |

Also checked on the emulator (no frame): `dumpsys window` lists `SECURE` in
the activity window's flags while "Hide in app switcher" is on and drops it
when it's off; the back button on the lock screen keeps the app on the lock
screen and closes the "Forgot it?" sheet without touching the pages under
it; after unlocking, back pops the page that was under the lock; a cold
start with the lock on opens locked; "Forgot it?" → "Remove hubs" lands on
Welcome and the next cold start isn't locked.

Not checked here: biometrics (the emulator had none enrolled, so the "Use
Face ID / fingerprint" row is hidden, as designed), the iOS blur cover, and
Face ID on a device.
