# Remote transport QA — 2026-10-05

Device: `emulator-5580`, `sdk_gphone64_x86_64`, Android 16. Build:
Camstead 0.1.0+1 debug, Flutter 3.47.5. The existing local Rust hub and cloud
rendezvous were used. The test disables the app repository's LAN connections
only; pairing and the comparison download use pinned HTTPS. No host firewall
rules, camera settings, cloud deployments or other paired devices changed.

This is a transport journey with no screen changes or screenshots. Stored
video stays in the app's private cache; local pairing material is in ignored
`private/` and `app/env/remote-qa.json`. Existing screen goldens still pass.

## Reproduce

1. Run the local cloud (`cd cloud && make local`). Run the hub with
   `--cloud-url http://127.0.0.1:8787` as documented in `hub/AGENTS.md`.
2. Get a fresh link with `cd hub && make pair`. That pairs only a hub's
   first device: on a hub that already has an owner, use an invite instead
   (Share on the owner's phone, or `POST /v1/pairing-codes` with the
   owner's token: a member). Put it in the gitignored `app/env/remote-qa.json`
   (never commit a real link):

   ```json
   {
     "CAMSTEAD_ENV": "e2e",
     "DEV_MENU": true,
     "DEMO_LIVE_EVENTS": false,
     "PAIR_URI": "<fresh camstead://pair link>",
     "HUB_HOST": "10.0.2.2",
     "RENDEZVOUS_URL": "http://10.0.2.2:8787"
   }
   ```

3. Run:

   ```bash
   cd app
   make e2e-remote DEVICE=emulator-5580 ENV=remote-qa
   ```

The journey pairs a temporary QA device, opens native WebRTC through the
rendezvous, checks the API, compares a downloaded clip byte-for-byte with
HTTPS, initializes the native video player, and forces reconnection. An owner
pairing also trims and deletes a copy, checking the live deletion update.
On an already paired hub this new device is a member: it instead asserts
that deleting an absent id returns 403. Teardown removes only its own pairing.

## Captured result

```text
CAMSTEAD_RESULT remote channel open: 5748 ms
CAMSTEAD_RESULT remote APIs: 5/5, connections=1
CAMSTEAD_RESULT remote clip: 71430 bytes, checksum matches, playable
CAMSTEAD_RESULT owner edit journey skipped: member pairing; delete returns 403
CAMSTEAD_RESULT remote reconnect: resynced, cameras loaded
00:14 +1: All tests passed!
```

The five calls were cameras, mode, storage, hub info and clips. The existing
71,430-byte clip exercised a multipart response. This is not proof of new
camera video or of traversal across two different internet connections.

An intermediate test incorrectly expected a member trim to return 403:
`Expected: <403>; Actual: <null>`. The contract permits member trims, so the
request succeeded. The test was corrected to check deletion of an absent id.
Only the copy created by that test was removed from local storage; its
original was retained. No QA device or trim-copy rows remained after cleanup.

## Automated checks

- `cd app && make check`: `245: All tests passed!`; analysis clean, goldens
  included. Covers altered signatures/senders/sessions, stale/future/replayed
  envelopes, malformed/interleaved response parts, deadlines, concurrent
  calls sharing a session, LAN preference, TLS failures, foreground LAN
  recovery, and no mutation replay after a lost response.
- `cd hub && make check`: 77 passed, 0 failed; format and clippy clean.
  Includes the shared Rust/Dart signature vector and oversized remote-body
  regression. A 9 MiB response succeeds; failed collection is an explicit
  502, never an empty 200. The v1 response limit is 64 MiB.
- Initial handoff: `cd cloud && make check`: 53 passed, 0 failed; format and
  clippy clean. The cloud was not modified.
- `tools/privacy_check.sh --all`: `privacy check: 603 file(s) OK`.

## Hardware and remaining checks

The camera still failed the bounded connectivity check:

```bash
for port in 9000 443 554; do
  if timeout 3 bash -c 'exec 3<>/dev/tcp/192.0.2.157/$1' _ "$port" 2>/dev/null; then
    echo "camera TCP $port: reachable"
  else
    echo "camera TCP $port: unreachable"
  fi
done
```

```text
camera TCP 9000: unreachable
camera TCP 443: unreachable
camera TCP 554: unreachable
```

A TCP 9000 scan of the same /24 also found no listener. Pending: fresh live
video and clip verification after the camera returns; owner-device trim and
delete; iOS; real outside-network P2P; TURN fallback. Remote helper selection
currently uses `RENDEZVOUS_URL` at build time. Firebase setup and push
registration/decryption remain separate next work.
