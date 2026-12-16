# Brand presets: any reachable camera by its brand

Date: 2026-10-18. Status: built.
Builds on ADR 0017 (camera code in the hub), 0020 and 0051 (ONVIF), 0049
(H.265), 0053 and 0054 (the Hikvision and Dahua drivers). Research:
`docs/research/2026-10-18-camera-brands.md`.

## Context

A camera that isn't a Reolink was added by ONVIF discovery or by pasting
RTSP links ("Other camera"). Owners rarely know their camera's RTSP path
(`/Streaming/Channels/101`, `/cam/realmonitor?channel=1&subtype=0`,
`/stream1`), most consumer brands need one step in the maker's app first
(Tapo's Camera Account, eufy's NAS switch), apps hand out links with the
login inside, and WS-Discovery is silent while ONVIF is off (Hikvision's
default). Hikvision locks an address out for 30 minutes after 5 wrong
logins, Dahua after 3.

## Decision

1. **A catalog in the hub**, `camstead-presets/catalog.json`, compiled
   in: 107 presets (a brand's product line each) merged from the
   research, with RTSP ports and address templates (`{host}`, `{port}`,
   `{ch}`, `{ch0}`, `{ch:02}`, `{ch0:02}`, `{user}`/`{pass}`), ONVIF's
   state and port, codecs, the default user, the lockout, one or two
   setup lines in the owner's words, match rules, a verification level
   and sources. A test checks every entry (templates, copy rules, unique
   ids). 89 are listed by default; unverified ones and those the hub
   can't add (cloud only, RTSPS only, MJPEG only, no paths known) only
   with `?all=true`, with why. Hand-edited from now on.
2. **`GET /v1/catalog`** (owners, admins): brands by name, their OEM
   names, each line's kind, channels, default user, lockout and setup
   lines. No addresses.
3. **`POST /v1/cameras` with `preset`**: the hub fills the templates for
   `host` (`host:port` overrides RTSP's port; a recorder's `channel` from
   1), then tries, in order, the brand's native driver where its
   unauthenticated check answers (`native`: `dahua`, ADR 0054; `hikvision`,
   ADR 0053), ONVIF where the preset says ONVIF is on with the
   camera's own login and its service answers without one, and the
   preset's RTSP addresses (DESCRIBE each once, one login; what plays is
   added, H.264 or H.265). **The first refused login stops it**, with
   the lockout in the message. Failures say what: `camera_auth_failed`,
   `no_stream`, `unsupported` (MJPEG), `camera_offline`,
   `already_added`. A Reolink preset is the Reolink driver; a link preset
   (UniFi Protect, eufy, DW Spectrum, SwitchBot's doorbell) takes the
   pasted link (UniFi's `rtsps://…:7441/…?enableSrtp` becomes
   `rtsp://…:7447/…`).
4. **No password in a stored link.** A pasted `rtsp://user:pass@…` is
   split into the link and its login by the app and again by the hub. A
   login in the path (Xiongmai's `user=…&password=…`) is kept as
   `{user}`/`{pass}` and filled only for the RTSP client; ONVIF links
   that carry one aren't kept (the preset's are used). Logs redact links.
5. **Discovery names brands** besides WS-Discovery (the ONVIF driver's):
   SADP (UDP 37020) and DHIP (UDP 37810) probes, open ports across the
   hub's /24s (554, 8554, 88) and on each device found, web servers'
   `Server:` and realm, MAC prefixes from the neighbour table. Each device
   gets `preset` and `brandName`; devices only those found are listed
   (brand `rtsp`). Nothing logs in. A hub on loopback only sends no
   probes; `CAMSTEAD_BRAND_SCAN=off` turns them off.
6. **The app**: Other camera opens a searchable brand list (names, OEM
   names as their own rows, no logos) and Paste link; a brand with
   several lines asks which; the brand's form shows its setup lines, the
   address (a discovered device's filled in), a recorder's channel, the
   login with its lockout. With a hub and in Phone only; the demo hub
   carries a copy of the catalog.

## Consequences

- Live view for most reachable brands without knowing a path; what each
  brand needs first is one line on the form.
- Nothing in the catalog was tried on a real camera of its brand: the
  paths come from makers' documents (61 listed presets) or community
  sources (28). Verified here against test patterns at the brands' paths
  behind a login, and fakes.
- An RTSP camera has no events or PTZ: brands with a native driver or
  ONVIF get those, the rest live view and clips. Since 2026-10-25 it has
  pictures (thumbnails, event and alert pictures) when its preset has a
  `snapshot` address (32 of the 85 presets with no driver of their own)
  and one JPEG came back from it as the camera was added, with the login
  its streams had just taken. The address is kept with `{user}` and
  `{pass}` as placeholders, and a refused login isn't asked again for 10
  minutes. Since ADR 0106 (2026-10-25) the others with an H.264 stream
  get theirs from one keyframe of their video, which the hub decodes when
  a picture is asked for; an H.265 camera still has none.
- The catalog is data: a wrong path is one JSON edit, checked by the
  tests, and the demo copy is regenerated (`app/tool/demo_catalog.sh`).
- HTTP banners are read with an unauthenticated `GET /` (no login, so no
  lockout); SADP and DHIP send none either.
