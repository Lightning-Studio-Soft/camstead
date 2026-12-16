# Set up a hub, 2026-10-25 (ADR 0103)

The owner: live view away from home works through a hub, and setting one
up should be easy ("providing links in the app to the hub or offer to
email a link to their email ... Maybe during onboard thats an option").
This journey walks the new path on a phone with no hub and no cloud.

- **Device:** emulator-5668, `camstead_api36` (Pixel 8, API 36
  `google_apis` x86_64, started `-read-only`), which has Gmail with no
  account signed in.
- **Build:** debug, `feat/hub-setup`, the hub library built for x86_64
  only; the default theme (Lagoon), 1× text. The three themes and 2× text
  are in the goldens (`app/test/goldens/goldens/linux/hub_setup_*.png`,
  `welcome*.png`, `cameras_away_*.png`, `camera_view_away_phone_only.png`).
- **Signed in:** a demo account (`sam@example.com`) and a stand-in for
  Camstead cloud that answers like `POST /v1/me/hub-setup-email`
  (`202`, `s***@example.com`). No email was sent: the route isn't deployed,
  and the journey never calls a cloud.
- **Signed out:** the phone's own `mailto:` draft, through the real
  `url_launcher`: Gmail opened, showing its first-run screen (no account
  on the emulator); on a phone with a mail account it is the draft with
  the subject and steps. Then Share, the system share sheet.
- **Captured** with `adb exec-out screencap` by `tool/capture_shots.sh`
  when the journey prints `CAMSTEAD_SHOT`; `CAMSTEAD_KEY 4` makes it press
  BACK over Gmail and the share sheet (the journey can't, and a covered
  app draws no frames).

```sh
adb -s emulator-5668 shell am force-stop com.google.android.gm   # Gmail starts fresh
cd app && make screenshots DEVICE=emulator-5668 \
  SHOT_TARGET=integration_test/hub_setup_shots_test.dart \
  SHOT_OUT=../docs/qa/2026-10-25-hub-setup
```

Result: `All tests passed!`; `results.txt`: the cloud was asked once
(signed in) and never again; the signed-out tap opened the mail draft.

| # | Screen | File |
|---|---|---|
| 1 | Welcome: Pair hub, Hub setup ("Watch from anywhere"), Phone only, Try demo | `01_welcome.png` |
| 2 | Set up a hub: On a computer, Use this phone (Android), Pair hub | `02_set_up_a_hub.png` |
| 3 | On a computer, signed in: "Sends it to sam@example.com" | `03_on_a_computer_signed_in.png` |
| 4 | Email me, signed in: "Sent to s***@example.com" | `04_email_me_sent.png` |
| 5 | On a computer, signed out: "Opens an email to send yourself" | `05_on_a_computer_signed_out.png` |
| 6 | Email me, signed out: the phone's mail app (Gmail, no account here) | `06_email_me_mail_app.png` |
| 7 | Share: the system share sheet with the steps and the link | `07_share_sheet.png` |
| 8 | Back to Set up a hub → Pair hub: the pairing screen | `08_pair_hub.png` |

Not covered here: the away entry points (Phone only off the home Wi-Fi
needs the hub inside the app and a network cut; their goldens and widget
tests cover them), the real email, and the site's page (its own
shots: `docs/qa/2026-10-25-hub-page/`).
