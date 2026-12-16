# "Away alerts": cloud alerts for phone-only homes (2026-10-11)

ADR 0018, item 3. In "Phone only" mode the hub runs only while the app does,
so Settings → Hub → **Away alerts** gives each camera an address on Camstead
cloud. In Away mode the hub points the camera's own webhook there. The cloud
seals each alert as if it came from this phone's hub and pushes it through
FCM, so the app opens it as usual. At home the webhook is cleared, and
turning the setting off closes the channels (`contracts/alerts.md`).

**Captured:** `away_alerts_qa.sh` on this machine, with the
`camstead_api36_b` emulator (`emulator-5580`, Android 16, API 36, Google APIs
image so FCM works) and a debug build of this tree (Lagoon theme). It used:
- the test E1 Pro (fw 3.1.0.4417), named "Living Room" in the app, with
  no frames captured;
- the dev cloud stack (`camstead-cloud-dev`).

```bash
nix develop -c docs/qa/2026-10-11-away-alerts/away_alerts_qa.sh emulator-5580 <out> <dev ApiUrl>
```

It runs `integration_test/away_alerts_test.dart`:
1. Phone only with the camera; the phone registers for push with its hub.
2. Away alerts on: the hub opens a channel per camera on the cloud.
3. Away mode: the hub sets the camera's webhook. Before that, the camera's
   own `TestWebHook` posts to the cloud over HTTPS and must get a 2xx.
4. The script posts a person alert to the channel, as the camera would. The
   phone must show it.
5. Home mode clears the webhook. Off closes the channels.

The script lists the camera's four webhook slots before, while armed and
after (addresses cut short).

| # | Screen | File |
|---|---|---|
| 1 | Settings → Hub on the phone's own hub: Away alerts, Off | `01_off.png` |
| 2 | "Send away alerts?" | `02_confirm.png` |
| 3 | On, paused at home | `03_on_home.png` |
| 4 | The alert pushed by the cloud: "Person · Living Room" | `04_notification.png` |

## Results

The journey's lines (`exit=0`):

```text
registered for push (fcm)
on in 359 ms (a channel per camera on the cloud)
armed in 3172 ms: the camera's own test reached the cloud
ALERTS_READY
the phone shows "Person · Living Room"
home: the camera's webhook is cleared
off: the channels are closed
```

The script's lines:
- the cloud answered the alert: `{"test":false,"sent":1}`
- before: slot 0 held the owner's address (disabled), slot 3 a test
  receiver, slots 1 and 2 were empty;
- armed: Camstead took slot 1 (the first free one) and left the others
  alone;
- after: the same as before.

## Not checked here

- **A real motion alert from the camera.** The camera's own posts were
  verified with its test (`type: TEST`, at arming). The person alert was
  posted by the script with the camera's body. Only `TEST` has been seen
  from the E1 Pro so far (a receiver on the LAN got no real alert in this
  session). The other type names follow Reolink's push types, and
  `camstead-alerts/src/webhook.rs` maps any unknown type to Motion.
- **iOS.** The cloud sends the same FCM message the hub does, and iOS push
  through FCM works since the APNs key fix (2026-10-12); Away alerts on an
  iPhone haven't been tried.
- **Prod, end to end.** The relay changes went to prod on 2026-10-12. There,
  only the routes were checked (a bad channel 400, an unknown one 404).
- **Rate limits and bad tokens** are covered by `cloud/crates/relay/tests/alerts.rs`,
  not here.
