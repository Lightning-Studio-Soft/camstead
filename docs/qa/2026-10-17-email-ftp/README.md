# Email alerts and FTP uploads, 2026-10-17

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset).

Reolink parity (ADR 0037, `contracts/hub-api.md` → "Email alerts and FTP
uploads"). The camera's own email and FTP through the driver and through a
fresh hub's API, on the test E1 Pro. The hub's own mail goes through a
real SMTP conversation. The app's screens are golden renders.

- **Camera:** Reolink E1 Pro ("E Series E330"), fw v3.1.0.4417, reset
  (factory login: `admin`, empty password). Every camera step held the shared lock (`app/tool/lock.sh camera`), one request at a
  time, never the siren.
- **Sinks the camera can reach:** `sinks.py` (standard library only) on
  the build Mac (`mac_sinks.sh`): SMTP on 18925 (STARTTLS
  offered), SMTPS on 18965, FTP with explicit TLS on 18921 (passive
  18930–18939), a throwaway self-signed certificate made there. The
  hub's own mail went to the same `sinks.py` beside the hub, on
  127.0.0.1:18926.
- **Logins** were test values (`camera@qa.test`, `qa-pass-1234`,
  `hub-qa-pass-5678`). The sinks log only whether the password matched.
- Mails and uploads with camera pictures or video were kept out of git and
  deleted after the checks (`mac_sinks.sh clean`).

## Commands

```sh
docs/qa/2026-10-17-email-ftp/mac_sinks.sh start          # the sinks on the Mac
cd hub && cargo build -p camstead-hub -p camstead-reolink --example email_ftp_probe && cd ..
CAM_PASS= app/tool/lock.sh camera nix develop .#rust -c \
  docs/qa/2026-10-17-email-ftp/run_all.sh <camera> <sink address> 300
docs/qa/2026-10-17-email-ftp/mac_sinks.sh log            # what reached the Mac
docs/qa/2026-10-17-email-ftp/mac_sinks.sh clean          # stop, delete everything there
```

`run_all.sh` runs `email_ftp_probe` (the driver alone; [`probe.txt`](probe.txt))
and then `hub_api_qa.sh` (a fresh hub; [`hub_api/hub_api.txt`](hub_api/hub_api.txt),
`hub_api/before-*.json` and `after-*.json`). Before anything changed, the
raw `GetEmailV20` and `GetFtpV20` (`action: 1`) were saved with `cam.sh`
as `private/email_before.json` and `private/ftp_before.json`.

## What the E1 Pro has

| | |
|---|---|
| Abilities | `email` ver 3, `ftp` ver 6 (channel), `supportFtpsEncrypt` 1, `ftpSubStream` 1, `ftpTest` 0, no `supportIfttt` |
| Email | server, port (1–65535), `ssl` (STARTTLS), `userName` (sender and login), password, `nickName`, 3 recipients, `attachmentType` (range 1: none or picture), interval 30 s, 1, 5, 10 or 30 min, a 168-hour week for `MD`, `AI_PEOPLE`, `AI_DOG_CAT` (and `TIMING`, left alone) |
| FTP | server, port, `onlyFtps` (FTPS only, or FTP allowed), mode auto/active/passive, anonymous, login, `remoteDir` (≤ 255), `streamType` 0–6 (stream and content), picture interval 2 s to 30 min, weeks for `MD`, `AI_PEOPLE`, `AI_DOG_CAT`, `TIMING` |
| Masked | email `userName` and addresses (`ca**ra@qa.test`, `o***r@qa.test`), FTP `userName` (`ca**ra`), both passwords (`***********`) |
| Partial writes | a `Set…V20` without a field keeps it, the password too |
| Tests | `TestEmail` / `TestFtp` with the masked object as read use the saved login (FTP: also the saved folder); `TestFtp` without a login: `-4 param error`; an SMTPS-only port: `-483 email network err` |

`streamType`, around the clock with pictures every 5 s, 45 s each: 1 uploaded the sub stream's MP4 and JPEGs, 3
only JPEGs, 5 only the sub stream's MP4. So 0 and 4 are main's with and
without pictures. 2 and 6 belong to an "ext" stream the E1 Pro lacks.

## The camera's own email and FTP (the driver; `probe.txt`)

- Email set to the sink with a test login: read back as written (the login
  and recipient masked).
- The camera's test mail arrived in plain and with STARTTLS. The sink saw
  the login (14 characters), and the password matched.
- A partial schedule write (pets off) kept the other weeks. A stale
  revision was refused before anything was sent.
- FTP set to the sink (FTPS, passive, `qa/probe`, the sub stream's video):
  read back as written.
- The test file `E1 Pro_00_<time>.txt` landed in
  `qa/probe/2026/10/17/` over TLS, with the password matching. The camera
  makes dated folders by itself (`autoDir` 1).
- Content changes (pictures only; main with pictures) read back.
- **Restore:** both written back from the saved raw objects. Value and
  range are identical to before.

## Through a fresh hub (`hub_api/hub_api.txt`)

- `capabilities.cameraEmail` and `cameraFtp` are true. `GET` email and ftp
  carry no `password` key.
- A stale revision gives `409`, a bad address `400`, a folder with `..`
  `400`.
- `PUT` email (the sink, a test login, the picture, 30 s, every
  detection): read back, the password not in the answer, video not
  offered.
- The camera's test mail succeeded plain and with STARTTLS.
- `PUT` ftp (FTPS, passive, `qa/hub`, the sub stream's video): read back,
  not cloud recording's. The camera's test upload succeeded.
- **The hub's own mail**, to the sink here (plain, a login on 127.0.0.1):
  - saved, with the password not shown back;
  - its test mail arrived, with the login matching;
  - in Away mode, a simulated person (dev console) mailed "Person at QA
    camera" with the camera's own JPEG (31 KB);
  - a simulated motion, which isn't chosen, mailed nothing;
  - `lastSentAt` set.
- **Restore through the API:** `GET` equals `before-*.json`, revisions
  included.
- Then, with the hub gone, the camera's raw `GetEmailV20` and `GetFtpV20`
  equal the first read: value, range and initial.
- Neither test password is in the hub's log. The log has no errors.

## Real alarms

Real alerts can't be scripted: the day and night stimulus (as in
`docs/qa/2026-10-17-detection`) raised the motion flag but no alarm mail,
three times. With the settings pointed at the Mac, a few real events showed
the rest:

| Attachment set | What happened |
|---|---|
| picture | "Person Detected from E1 Pro…" and "Motion Detected from E1 Pro…", each with a 180 KB JPEG, within 4 s of the event |
| video | on motion the FTP upload sent an MP4 (sub stream), twice. One person event sent no mail in the next 90 s |

The camera keeps `attachmentType` 2, but its range says 1, and the one
real event with video attached sent no mail. So the hub offers what the
range allows: none or picture on the E1 Pro (hub/agent-notes/reolink.md).

## Screens (golden renders)

`app/test/goldens/delivery_golden_test.dart` and
`organize_golden_test.dart` (the camera settings rows), in Lagoon, Lagoon
Night and Sunrise at 1× and 2× text, demo data. `screenshots.sh` copies
them here.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings: Email alerts and FTP upload rows (a doorbell: the hub mails for it, no FTP) | [01_camera_settings.png](01_camera_settings.png) |
| 2 | Email alerts, the camera's own (owner) | [02_email.png](02_email.png) |
| 3 | The same as an admin (read-only) | [03_email_read_only.png](03_email_read_only.png) |
| 4 | The week editor (motion, nights) | [04_email_week.png](04_email_week.png) |
| 5 | Email alerts for a camera that can't mail: the hub's mail for it | [05_email_hub_camera.png](05_email_hub_camera.png) |
| 6 | The same in Phone only: needs a hub | [06_email_phone_only.png](06_email_phone_only.png) |
| 7 | FTP upload to the owner's server | [07_ftp.png](07_ftp.png) |
| 8 | FTP upload while cloud recording uses it | [08_ftp_cloud_recording.png](08_ftp_cloud_recording.png) |
| 9 | Settings → Email, the hub's own mail | [09_hub_email.png](09_hub_email.png) |
| 10 | Settings → Email in Phone only | [10_hub_email_phone_only.png](10_hub_email_phone_only.png) |

## Not checked here

- **A video-attached alarm mail** (the E1 Pro doesn't offer it) and the
  camera's `TIMING` email.
- **Plain FTP with no TLS at all.** `onlyFtps` 0 is kept, and the sink
  offered TLS, which the camera used.
- **The hub's SMTP over TLS or STARTTLS to a real provider.** The sink is
  plain. The certificate is checked against Mozilla's roots, which a
  self-signed sink can't pass.
- **The plan builder's "Replace your FTP upload?"** against the hub inside
  the app on a phone. It's covered by cubit tests and the hub's
  `tests/delivery.rs`, end to end with a fake cloud.
