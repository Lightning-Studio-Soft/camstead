# Restore after a reinstall, and camera claims (2026-10-12)

ADR 0028, `contracts/homes.md`. An owner links the hub to their Camstead
account; after the app is deleted and installed again, signing in lists
the home and **Rejoin** makes the phone its owner again, from the home
network only. A camera the account claimed can't be added by a second
account's hub: it gets "Belongs to another home" and asks the owner.

**Captured (Android):** `restore_qa.sh` on this machine with the
`camstead_api36_b` emulator (`emulator-5580`, Android 16, API 36), debug
builds of this tree (Lagoon theme). This machine also ran, all fresh:
- Camstead cloud locally (`camstead-cloud` on DynamoDB Local, fake mail
  and FCM, the e2e sign-in code), reached at its LAN address;
- two hubs (`hub/target/debug/camstead-hub`), A and B, whose Camstead
  cloud is that one (away access on, so both check claims);
- a test-pattern camera named "Front Door": ffmpeg's `testsrc2` through
  mediamtx, driven by the sample external driver, which reports the serial
  `SAMPLE-127.0.0.1` so it can be claimed. No real home, no real camera.

```bash
cd cloud && make ddb-local   # once
nix develop -c docs/qa/2026-10-12-restore/restore_qa.sh emulator-5580 <out>
```

The journeys are `app/integration_test/restore_link_test.dart`,
`restore_rejoin_test.dart` and `claim_test.dart`. `flutter test`
uninstalls the app when a journey ends, so the second one starts on a
fresh install: that's the reinstall. The script's own checks go to
`<out>/qa.txt`.

| # | Screen | File |
|---|---|---|
| 1 | The app paired with hub A as its owner (the pairing link the hub printed) | `01_paired.png` |
| 2 | Settings → Account, signed in as account A by email: Plan (Free), Your homes (none yet), Requests, Sync settings | `02_signed_in.png` |
| 3 | Settings → Hub after linking: "Hub linked", Account shows the masked email, then Backup and Alert history | `03_linked.png` |
| 4 | The test pattern added as "Front Door"; the hub claimed it for account A | `04_camera_claimed.png` |
| 5 | After the reinstall: Welcome → Restore → signed in as A: "Restore your homes", Home "Not on this phone", Rejoin | `05_homes_after_reinstall.png` |
| 6 | Rejoin (3.5 s, at home): the home's grid with Front Door | `06_rejoined.png` |
| 7 | Settings → Hub: "You are Owner"; the old pairing of this phone is now an admin | `07_owner.png` |
| 8 | A fresh install paired with hub B and signed in as account B adds the same camera: "Belongs to another home" with Ask owner and Take over | `08_belongs_to_another_home.png` |
| 9 | Ask owner: "Request sent", the request waiting in Settings → Account → Requests | `09_request_sent.png` |

What the script checked around the journeys (`qa.txt`, this run):
- after linking, account A lists the home; hub A has one device, the
  owner;
- a rejoin token for hub A sent from loopback (not the home network):
  `403 not_home`; sent from the home network with another phone's key:
  `401 rejoin_refused` ("another phone's token"); account B asking for
  hub A's token: `404`;
- after the rejoin, hub A's devices are `admin` (the old pairing) and
  `owner` (the reinstalled app); its log has "rejoined as owner from the
  home network … demoted=1";
- hub B has no camera ("not added: another home claims this camera");
  account A has one incoming request for Front Door from `o***@…`, and
  the local mail outbox has "Someone asked to join" for account A.

Not shown here (covered by tests: `hub/crates/camstead-hub/tests/homes.rs`,
`cloud/e2e/tests/homes.rs`, the app's widget tests and goldens): the
owner approving the request and the asker joining with the sealed invite,
take-over after a factory reset with the email to the previous owner,
backups and restore, alert history, settings sync. Not verified: iOS, real
email delivery (SES), a real camera's factory reset.
