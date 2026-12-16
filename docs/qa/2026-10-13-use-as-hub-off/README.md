# "Use as hub" off again: the phone stays online (2026-10-13)

ADR 0018. On 2026-10-13, while the Play permission videos were being
recorded, the grid once stayed "Hub out of reach" for over 30 s after
Settings → Hub → Use as hub → Turn off. The hub was answering on
127.0.0.1:47443 at the time, and a cold start of the app fixed it.

## What was wrong

The app reached the hub inside it like any other hub. In home mode, that
hub reports its home-network addresses (10.0.2.15, 10.0.2.16 on the
emulator) and a helper, so the app on the same phone:
- moved its link to its own hub onto those addresses ("hub moved to
  10.0.2.16:47443");
- sometimes opened a WebRTC session through the helper to its own process
  (`[remote] … data channel ready`).

Both show in the log of the run before the fix. Turning Use as hub off
restarts the hub on loopback only, with no helper:
- the home-network addresses stop answering, and the app had to fail,
  probe and move back;
- on a helper session, API calls timed out and marked the link offline.
  The socket still looked open until WebRTC gave up on the peer (about
  30 s), so nothing reconnected until then.

## The fix

- `RealHubRepository(onDevice: true)` for the hub inside the app (its id
  is `LocalPrefs.kPhoneHub`). It always uses the loopback address and never
  relocates or goes through the helper. A failed connect waits for the
  hub to come back.
- `UseAsHubCubit` nudges the link after each restart, so it reconnects at
  once instead of after the socket's backoff.
- Logs:
  - `Log.i/w/e` now print in every build (before, only debug builds did,
    so a store build said nothing in logcat);
  - the link logs each change with how long it lasted (`[hub] link online
    after 4.4 s → offline (lan, 127.0.0.1:47443)`);
  - the socket logs its first retries, and the phone hub logs each mode
    switch and how long the restart took.

  Read them with `adb logcat -s flutter`. The hub's own log is
  `files/phone-hub.log` in the app's data.

## How it was checked

**Captured:** `off_qa.sh` on this machine, with the `camstead_api36`
emulator (`emulator-5590`, Android 16, API 36) and a debug build of this
tree (Lagoon theme). This machine also ran:
- a test-pattern camera, ffmpeg's `testsrc2` served by mediamtx, so no real
  home is shown;
- a self-hosted helper (`camstead-selfhost` on :8897), picked as "Camstead
  cloud" for away access.

```bash
nix develop -c docs/qa/2026-10-13-use-as-hub-off/off_qa.sh emulator-5590 <out> 5
```

It runs `integration_test/use_as_hub_off_test.dart`: Phone only with the
camera, then Use as hub on and off, five times. It fails when the link
isn't back within 5 s.

**Before the fix**, 3 cycles: each came back within 1 s this time, but
the log shows the wandering:
- in cycle 2 the link moved to 10.0.2.16 and opened a helper session to
  its own hub;
- in cycle 3 it moved five times in home mode (10.0.2.15, 127.0.0.1,
  10.0.2.16, 10.0.2.15, 10.0.2.16), then back to 127.0.0.1 after Turn off.

**After the fix** (`results.txt`, `exit=0`):

```text
off 1: the hub restarted in 155 ms, online 248 ms later (the link dropped), route lan
off 2: the hub restarted in 122 ms, online 227 ms later (the link dropped), route lan
off 3: the hub restarted in 170 ms, online 231 ms later (the link dropped), route lan
off 4: the hub restarted in 133 ms, online 0 ms later (the link dropped), route lan
off 5: the hub restarted in 129 ms, online 0 ms later (the link dropped), route lan
```

Every link line was on `127.0.0.1:47443`, with no "hub moved" and no
helper session. A profile build of the same tree printed `[phone-hub]
running at 127.0.0.1:47443 in 40 ms` and `[hub] link connecting → online`
to logcat.

| # | Screen | File |
|---|---|---|
| 1 | Settings → Hub after the fifth Turn off: Use as hub Off | `01_after_off.png` |
| 2 | The camera grid next: online, no "Hub out of reach" | `02_grid.png` |
