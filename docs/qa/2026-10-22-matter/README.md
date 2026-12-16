# Matter cameras: QA (2026-10-22, ADR 0063)

Two virtual Matter cameras through a fresh hub, on a network of their own:
`matter_qa.sh` re-runs itself in a private network namespace
(`unshare -rn`) with only the loopback and a dummy link (`d0`,
10.77.0.1/24, fd77::1/64, a default route through it so the cameras find
their own address). No packet leaves it, mDNS included, so nothing on the
home network is seen or commissioned, and the test camera is never
touched. No emulator, no siren.

```
nix develop .#rust -c docs/qa/2026-10-22-matter/matter_qa.sh docs/qa/2026-10-22-matter <rs-matter checkout>
```

The rs-matter checkout is `https://github.com/project-chip/rs-matter` at
tag `v0.4.1` (the version the hub depends on); the script builds its
`webrtc_camera` example there (`--features webrtc`) before it enters the
namespace, as it builds the hub and `camstead-matter`'s
`fake_matter_camera`. Logs and the hub's data go to `private/run/`
(gitignored); the results to `qa.txt` here.

## What it checks

| # | Check | Result (2026-10-22) |
|---|---|---|
| 1 | rs-matter's own camera example (unchanged, streaming `camstead-cloudkeys`' testsrc2 pattern, 320×180 at 10 fps) found by its manual code over mDNS (`_matterc._udp`, `_S15`) on the hub's own LAN | ok, added in 5.0 s |
| 2 | Commissioned: PASE, the hub's root and NOC, CASE over TCP, `CommissioningComplete`; the hub's fabric on its node | ok |
| 3 | Online from its events; kept: `matter1:…`, never the code | ok |
| 4 | Live view in headless Chrome through the hub's console (`?soak=sub`): the camera's WebRTC session to the hub, the hub's to Chrome (the hub's offer is ~4.2 KB, over CASE on TCP) | ok: 197 frames by the 20th second, 320×180, connected |
| 5 | `EndSession` once nobody watched (the example logs `session 1 ended (UserHangup)`) | ok |
| 6 | A snapshot: `409` (the example has the Video feature only) | as expected |
| 7 | Removed: `RemoveFabric` answered OK; the example's stored files 2 → 1 | ok |
| 8 | `camstead-matter`'s fake (another app's fabric first) added with its QR code's text | ok |
| 9 | The fake's fabrics `["Other app","Camstead"]` | ok |
| 10 | A snapshot with `CaptureSnapshot` | ok: HTTP 200, a 16×9 JPEG (223 bytes) |
| 11 | Live view with sound: the fake's Opus, G.711 in the hub, Opus to Chrome | ok: 196 frames and 979 audio packets by the 20th second, nothing concealed |
| 12 | Motion (Zone Management's `ZoneTriggered`/`ZoneStopped`) and a ring (a Generic Switch's `InitialPress`) as hub events | ok: `["motion","visitor"]` |
| 13 | Removed while its session ran (Chrome killed, the hub not yet told): `EndSession` first, then `RemoveFabric`; back to `["Other app"]` | ok: sessions now 0, ended 1 |
| 14 | No setup code, QR text or passcode in the hub's log | ok |

The first run found two faults, both fixed before the run above:
rs-matter 0.4.1 reused the example's finished PASE session for the fake at
the same address (the PASE half now runs on a throwaway node), and the
script waited 40 s for `EndSession` while a killed Chrome viewer holds a
session for ~60 s (it waits 120 s).

## Not covered

- Any real Matter camera (Aqara G350, Tapo C260, C560WS, C660, Ezviz C6c
  4K): none was within reach, and none on the LAN may be commissioned.
  Real cameras may want `VideoStreamAllocate` before `ProvideOffer`, may
  only take `SolicitOffer`, may lack TCP or send another SDP; none of that
  is exercised.
- Device attestation (not checked), snapshots from anything but the fake
  (the example has no Snapshot feature; the fake answers `CaptureSnapshot`
  with a 16×9 one-colour JPEG), the app's setup-code step on a phone
  (widget tests and goldens only), mDNS discovery on a phone (Phone only)
  or across a real Wi-Fi network.
