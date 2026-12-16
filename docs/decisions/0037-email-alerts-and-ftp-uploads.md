# Email alerts and FTP uploads

## Context

Reolink parity (docs/FEATURE_PARITY.md) asks for email alerts and FTP
uploads. Decided on 2026-10-05: the hub provides them when a
camera can't. Reolink cameras do both themselves (`GetEmailV20`,
`GetFtpV20`). They show their logins and addresses masked and keep a
password a write leaves out (checked on the E1 Pro, 2026-10-17). A camera
has one FTP destination, and cloud recording without a hub already uses it
(ADR 0034).

## Decision

1. **The camera's own first.** For a camera that mails or uploads by
   itself, the hub reads and writes its settings: a fresh read, the
   camera's choices, only what changed, then a read back. Passwords are
   write-only. A masked field is replaced, never written back. A test
   checks what's saved.
2. **The hub mails for every other camera.** It sends over SMTP (lettre,
   rustls on aws-lc, Mozilla's roots) for the cameras and detections the
   owner picks, with the event's picture. Its mail rides the push
   pipeline (`AwayAlerts`), so Home and Away apply as for pushes. It also
   has its own quiet hours, which let doorbell rings through. It sends at
   most one mail per camera an interval, and 20 a minute or 500 a day,
   like the relay. The SMTP password is kept like camera passwords (hub
   database, backups). A login without encryption goes only to a server
   on the home network.
3. **Phone only offers only the camera's own email.** The hub inside the
   app runs only while it's open, so its mail is `available: false` and
   the app says "Needs a hub at home".
4. **One FTP destination, never taken silently.** While cloud recording
   uses the camera's FTP, the API marks it (`cloudRecording`) and refuses
   edits (`409 ftp_in_use`). The app then shows one line and the way to the
   plan. A plan never replaces the owner's own upload: the hub waits and
   says why. The app asks "Replace your FTP upload?" and, on yes, turns
   the owner's upload off. The hub then takes it at once. When the plan
   ends, the hub clears only what it set.
5. **No hub FTP for now.** The hub already copies clips to a NAS folder or
   a bucket (ADR 0010). An FTP target for cameras without one is left for
   later.

## Consequences

Cameras that can mail and upload by themselves keep doing so with no hub,
and every other camera gets mail from the hub. Masked fields mean the app
can't show a camera's saved login and recipients in full; it says so. The
owner's own FTP password can't be put back after cloud recording ends: the
camera never gives it.
