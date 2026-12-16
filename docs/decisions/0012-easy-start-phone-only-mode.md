# Easy start: phone-only mode, new cameras, discovery

**Changed by ADR 0018 (2026-10-11):** "Just this phone" runs the hub inside
the app. Remote viewing through Reolink's P2P and the Bluetooth / Wi-Fi QR
setup are not built: Reolink's terms forbid them without its consent.

## Context

Camstead should be usable by people who aren't technical (2026-10-09):
add a camera and go, with or without a hub, including a camera fresh out of
the box, found automatically on the network or over Bluetooth, the way the
Reolink app works. Reolink's app needs no hub. Each camera keeps a connection
to Reolink's P2P servers (`p2p.reolink.com`, UDP hole punching, relay as a
fallback). The app finds the camera by the 16-character UID on its sticker,
and the password stays between the app and the camera. Rules 2 and 3 have so
far forbidden both: no Reolink P2P, and camera passwords only on a hub.

## Decision

Phase **2d. Easy start** (research §8), with two setups offered at first run:

1. **With a hub** (recommended; all features). Nothing changes: the hub is
   the camera's only client, and remote access goes through our rendezvous.
2. **Just this phone.** The app talks to the cameras itself, through the
   hub's open driver crates embedded as a native library (ADR 0017).
   - **At home:** live view, PTZ, siren, light, settings and SD playback.
   - **Camera passwords** stay in that phone's Keychain or Keystore, never
     synced and never sent to any cloud.
   - **Remote viewing** is an opt-in, labelled "uses Reolink's servers",
     through the camera's own UID/P2P. It is off by default and never used
     with a hub.
   - **Moving to a hub later** is one tap: the hub takes the cameras and
     their passwords, and the phone drops its copies.
3. **New cameras.**
   - Scan the sticker's QR code (UID), or tap a camera found on the network.
   - Give it Wi-Fi over Bluetooth where the model supports it, or by showing
     it a Wi-Fi QR code from the phone. Ethernet always works.
   - The app sets a strong generated admin password and names the camera.
   - Unless remote-by-UID was chosen, it turns off the camera's UID and
     cloud features.
4. **Discovery without typing:**
   - Cameras: Reolink's LAN broadcast (it carries the UID), port scans
     (today), and ONVIF WS-Discovery for other brands.
   - Hubs: mDNS (`_camstead._tcp`), and Bluetooth advertising from the
     hub box or the Android hub app.
5. **Clean room.** The P2P and Bluetooth protocols are implemented from our
   own captures of our own devices. Neolink's code and docs are AGPL, so we
   never read them.

## Consequences

**Phone-only mode is honest about its limits.** It has no recording to NAS
or bucket, no automatic Home/Away and no activity log. Live view and control
away from home only go through Reolink's P2P (the opt-in above): nothing can
open a connection into the home without a device there.

**Alerts and clips can still come through our cloud (added 2026-10-09).** The
camera can reach an internet server on its own, so the app sets it up at home
to send events straight to the Camstead cloud, which pushes them to the phone:

- **Webhook** (`SetWebHook`, newer models and firmware) for alerts within
  seconds.
- **Email** (SMTP, any model, at least 30 s apart) with a snapshot, when
  there's no webhook.
- **FTPS** upload of clips and snapshots for history (explicit FTPS only,
  never plain FTP).

Each camera gets its own unguessable ingest address. The cloud never holds
the camera password. It keeps alert snapshots and clips for 24 hours, so an
alert opens its clip, and longer only with cloud recording (phase 4b,
ADR 0016). Support for the test E1 Pro is to be checked (`GetAbility`);
Reolink doesn't list it for webhooks.

**Remote by UID trusts Reolink's servers** with connection metadata, and
with video when they relay. Published research found weaknesses in that
P2P, which is why it's opt-in, off by default and labelled.

**Rules 2 and 3 gain one narrow exception each,** for this mode only.

**Sharing in phone-only mode** uses per-person camera users with fewer
rights, not the admin password. Removing that camera user revokes the
person. Full roles need a hub (ADR 0009).

The protocol work (P2P, Bluetooth, the Wi-Fi QR format) needs captures from a
camera and a phone, and may differ by hardware version.