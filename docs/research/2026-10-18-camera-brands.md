# Camera brands: what Camstead can reach locally

Date: 2026-10-18 (research), condensed 2026-10-19. Two desk-research
passes, merged here: the **security and prosumer** makers (Hikvision and
Dahua with their OEMs, the enterprise makers, UniFi, TP-Link VIGI,
Uniview, Milesight, the budget DIY kits) and the **consumer and
smart-home** makers (Tapo, Wyze, eufy, Aqara, Xiaomi, Ezviz, Imou, Tuya
and the white-label app families, the cloud-first ecosystems). The brand
preset catalog (`hub/crates/camstead-presets/catalog.json`, ADR 0052) is
built from it; each preset's `sources` start at its section here.

**Nothing here was tried on a real camera of the brand.** The facts come
from makers' documents, open-source code (read with `gh api`), and two
databases queried on 2026-10-18: the
[ONVIF conformant-products database](https://www.onvif.org/conformant-products/)
and the [IEEE OUI registry](https://standards-oui.ieee.org/oui/oui.csv).
Markers: **(unverified)** = no primary source; **(community)** = forums,
other projects' docs or the crowd-sourced iSpy camera list; **facts only**
= a source we may read but not copy.

Since the research, the hub gained H.265 video (ADR 0049), ONVIF v2
(Media2, HTTP Digest, events from message items, presets, the codec
switch; ADR 0051) and a native Dahua driver (ADR 0054). Where the
research said "H.265 doesn't play", read "plays, where the phone decodes
it"; where it said "ONVIF misses H.265 profiles", read ADR 0051.

## Tiers

What the hub can do decides the tier:

| Tier | Meaning |
|---|---|
| **A** | Works through the generic ONVIF or RTSP driver; a preset saves typing. |
| **B** | Needs a preset with steps: a camera account, an RTSP or ONVIF switch, a codec change, a separate ONVIF user, a quirk. |
| **C** | Worth a native driver or protocol: a rich local API (typed AI events, presets, lights, recorder channels) or a vendor's own stream. |
| **D** | Cloud only: no local path, or one that needs the vendor's cloud for every session. |

A brand often has two: "A (live) / C (full)".

## Summary

1. **The sub stream is the universal path; the main stream is often
   H.265.** H.265 by default on Hikvision 4K/8MP, TP-Link VIGI (H.265+),
   i-PRO's stream 1, Uniview, Ezviz 2K+, newer Tapo 2K firmware, Xiaomi,
   Imou; H.265 only on the Annke C800. H.264 by default: Axis (unless
   asked), Hanwha profile 2, Bosch CPP7.3, Amcrest 2–5 MP, UniFi
   "Standard", Foscam, Grandstream, Digital Watchdog, Aqara, most budget
   kits. "Smart codec" modes (H.264+, H.265+, Smart Coding, U-Code)
   stretch the GOP and are worth turning off for live view.
2. **Lockouts punish retries.** Hikvision locks the client's address for
   30 minutes after 5 bad logins; Dahua after 3 (its spec's example,
   `LoginFailLockTime` 1800 s), ONVIF included; Uniview 6 tries / 10 min;
   Grandstream 5 / 5 min; Bosch "strict" since fw 6.60. The hub stops at
   the first refused login (ADR 0052, 0054).
3. **Separate ONVIF accounts:** Hikvision (ONVIF off since V5.5.0, its own
   user list), Dahua (its own list), Axis (no ONVIF until an ONVIF account
   exists), Mobotix (off, its own user), Digital Watchdog V-Class, Bosch
   (only `service`). So a brand's admin login goes to RTSP (or its native
   driver), not to ONVIF.
4. **Most of the reachable mass market needs one step in the maker's app
   first:** Tapo's Camera Account, Wyze's RTSP firmware (Feb 2026), eufy's
   NAS (RTSP), Aqara's RTSP LAN Preview, Ezviz's LAN Live View switch,
   SwitchBot's Camera Account, Wansview's Local Account, UniFi Protect's
   per-quality RTSP toggle. That is what a preset's setup line says.
5. **Credentials inside links:** links pasted from the eufy, Aqara and
   Wyze apps carry a generated login; Xiongmai's RTSP and ONVIF stream
   URIs put the login in the path (`/user=admin&password=…`). The hub
   splits them out (ADR 0052) and keeps `{user}`/`{pass}` placeholders.
6. **WS-Discovery misses many cameras:** it's silent while ONVIF is off
   (Hikvision's default, Axis before an ONVIF account, Mobotix, newer
   Reolink firmware). Makers' own probes find them, often with the model,
   channel count and activation state (table below).
7. **Camera audio is usually G.711** (Hikvision µ-law, Dahua A-law, VIGI,
   Tapo, the white-label boards); AAC on Ezviz, Milesight, Uniview,
   UniFi, Aqara, D-Link.
8. **RTSPS** (retina refuses `rtsps://`; the hub plays it since
   2026-10-19 through its own TLS bridge, ADR 0055): Bosch INTEOX ≥ 8.90
   and Bosch Smart Home Gen 2 serve only RTSPS on 9554; UniFi serves plain
   RTSP on 7447 next to RTSPS on 7441; Wyze's RTSPS on 322 is on by
   default and can be turned off.
9. **The US ownership leaders can't be reached locally.** Ring, Nest,
   Blink, SimpliSafe, ADT and Arlo are cloud only (D); none shipped a
   Matter camera by October 2026.
10. **Security:** warn on Hikvision firmware before build 210628
    (CVE-2021-36260, CISA KEV) and the 2014–2016 builds (CVE-2017-7921);
    Dahua before 2021-06 (CVE-2021-33044/33045); Xiongmai boards
    (default logins, unauthenticated ONVIF, many CVEs).
11. **US caveat:** Hikvision and Dahua are on the FCC Covered List
    (widened 2026-06-26 to import and marketing); installed units stay
    common and OEM brands carry the same hardware. Tiandy is on the US
    Entity List.

## Discovery protocols

| Probe | Brands | Port | What it says |
|---|---|---|---|
| SADP (XML) | Hikvision and OEMs; finds **inactive** cameras | UDP 37020, multicast 239.255.255.250 | model, MAC, firmware, `Activated`, channel counts, Hik-Connect on/off |
| DHIP (`DHDiscover.search` behind a 32-byte header) | Dahua and OEMs | UDP 37810 | model, class (IPC, NVR, VTO), vendor, channel counts |
| Xiongmai "XM" | XMEye / NetSurveillance boards | UDP 34569 | (not used yet) |
| Ubiquiti discovery | UniFi consoles and cameras | UDP 10001 | (not used yet) |
| VIGI ODP | TP-Link VIGI / Omada cameras | UDP 23001 | (not used yet) |
| SUNAPI | Hanwha Vision | UDP 7701 → 7711 | (not used yet) |
| Bonjour | Axis (`_axis-video._tcp`), Mobotix, Milesight, Aqara (`_aqara._tcp`) | mDNS | (not used yet) |
| RCP+ | Bosch | UDP 1757, 1800 | (not used yet) |
| Foscam `MO_I` | Foscam | UDP 10000 | (not used yet) |

ADR 0052 uses SADP, DHIP, open ports (Tapo 443 + 554 + 2020 + 8800,
Dahua 37777, Xiongmai 34567, Vstarcam 10554, ACTi 7070, Hanwha
recorders 558), web servers' `Server:` names and login realms
(`Hikvision-Webs`, `DNVRS-Webs`, `uc-httpd`, `hi3510`), WS-Discovery's
manufacturer (the ONVIF driver's) and MAC prefixes. A MAC prefix is weak:
Wi-Fi models show the Wi-Fi module's maker, and makers share prefixes
across products.

## ONVIF conformance

From the database, devices only, counted per profile (a device can have
several).

| Company (as listed) | Devices | S | T | G | M |
|---|---|---|---|---|---|
| Hikvision | 7,033 | 7,027 | 5,391 | 6,537 | 602 |
| Dahua Technology | 3,736 | 3,686 | 3,126 | 3,026 | 748 |
| Zhejiang Uniview | 1,999 | 1,999 | 1,537 | 1,401 | 342 |
| Shenzhen TVT (ODM) | 1,030 | 1,001 | 664 | 857 | 473 |
| Longse (ODM) | 884 | 884 | 861 | 861 | 159 |
| i-PRO | 809 | 796 | 655 | 672 | 411 |
| Axis | 781 | 779 | 396 | 610 | 326 |
| Hanwha Vision | 606 | 603 | 488 | 486 | 207 |
| Tiandy | 572 | 572 | 479 | 348 | 152 |
| Honeywell | 529 | 529 | 234 | 323 | 161 |
| ACTi | 520 | 520 | 184 | 248 | 51 |
| IDIS | 495 | 495 | 158 | 67 | 53 |
| Vivotek | 461 | 461 | 192 | 355 | 75 |
| IQSIGHT (Bosch video) | 409 | 409 | 369 | 370 | 302 |
| GeoVision | 388 | 388 | 149 | 116 | 55 |
| Hangzhou Huacheng (Imou) | 309 | 0 | 309 | 0 | 0 |
| LT Security (LTS) | 303 | 303 | 161 | 298 | 7 |
| Avigilon | 295 | 291 | 205 | 180 | 130 |
| Pelco | 249 | 249 | 197 | 204 | 135 |
| Milesight | 166 | 166 | 157 | 157 | 121 |
| TP-Link Systems | 164 | 146 | 63 | 65 | 0 |
| Digital Watchdog | 148 | 148 | 56 | 29 | 45 |
| Reolink | 125 | 0 | 125 | 0 | 0 |
| Sunell | 115 | 115 | 94 | 100 | 71 |
| D-Link | 113 | 113 | 14 | 8 | 7 |
| Mobotix | 84 | 84 | 53 | 61 | 31 |
| Lorex | 81 | 81 | 81 | 59 | 23 |
| Cisco (Meraki) | 32 | 32 | 0 | 10 | 0 |
| IC Realtime | 31 | 31 | 10 | 10 | 9 |
| Grandstream | 14 | 14 | 0 | 0 | 0 |
| Ubiquiti, Ezviz, Verkada, Eagle Eye | 0 | – | – | – | – |

No company entry (any "ONVIF" on the box is a self-claim): Foscam, Swann,
Night Owl, Amcrest, Annke, EmpireTech, Sricam, Xiongmai, Zosi, ANRAN,
Hiseeu, SV3C, Vstarcam, Wansview. Profile S ends on 2027-03-31 (it
mandates WS-UsernameToken); Profile T uses HTTP Digest or TLS. A
Profile-T-only listing doesn't mean Media1 is gone (Reolink is listed T
only and works with a Media1 client).

## Overview

| Brand / line | Tier | Local live view | Codec (main / sub) | ONVIF | Local events | Discovery | Best reference (licence) |
|---|---|---|---|---|---|---|---|
| Hikvision cameras (HiWatch, HiLook, Prama, LTS Platinum, Hik-made Annke) | A / C | `/Streaming/Channels/{ch}01`, `{ch}02` :554 | H.264 or H.265 / H.264 | off since V5.5.0; own users | ISAPI `alertStream` | SADP; 84 OUIs; `Hikvision-Webs` | pyHik (MIT), go2rtc `isapi` (MIT) |
| Hikvision NVR / DVR | A / C | same, `ch` = 1..N on the recorder | per camera | some conformant | one `alertStream` | SADP (channel counts); `DNVRS-Webs` | pyHik (MIT) |
| Ezviz mains cameras | B / D | `/Streaming/Channels/101`, `102` once RTSP is on | H.264 (1080p) / often H.265 (2K+); AAC | not conformant | cloud only | SADP; 15 OUIs | pyEzvizApi (Apache-2.0) |
| Dahua cameras | A / C | `/cam/realmonitor?channel={ch}&subtype=0\|1` | often H.265 / H.264 (unverified) | own user list | `eventManager.cgi?action=attach` | DHIP; 37777 | rroller/dahua (MIT) |
| Dahua NVR / XVR | A / C | same, `channel=N` | per camera | profiles often lack an encoding | same attach | DHIP (channel counts) | rroller/dahua (MIT) |
| Dahua VTO doorbells | B / C | same | H.264 (unverified); G.711A | S/T | attach (`BackKeyLight`) | DHIP | rroller/dahua (MIT) |
| Amcrest | A / C | Dahua path | H.264 (4K: H.265) | separate user | attach | DHIP; WS-Discovery | rroller/dahua (MIT); python-amcrest is GPL-2.0 |
| Lorex (Dahua-made) | A / C | Dahua path, `channel={ch}` | unverified | S/T/G | attach (some) | DHIP; OUI 00:1F:54 | rroller/dahua (MIT) |
| EmpireTech / Loryta, IC Realtime, old Q-See | A / C | Dahua path | as Dahua | as Dahua | attach | DHIP | rroller/dahua (MIT) |
| Imou mains cameras | B / D | Dahua path; `admin` + device password or Safety Code | often H.265 main | Profile T only | attach where CGI exists | DHIP; 37777 | rroller/dahua (MIT) |
| Axis | A / C | `/axis-media/media.amp?videocodec=h264` | H.264 unless asked | off until an ONVIF account | VAPIX events | Bonjour, WS-Discovery | `axis` (MIT) |
| Hanwha Vision / Wisenet | A / C | `/profile2/media.smp`; NVR `:558/LiveChannel/{ch0}/…` | H.264 on profile 2 | on, S/T/G/M | SUNAPI `eventstatus.cgi` | WS-Discovery, SUNAPI | Hanwha KB (facts) |
| Bosch | A / B / C | `/?inst=1`, `/?inst=2`; INTEOX ≥ 8.90 RTSPS only | H.264 | on, `service` user | ONVIF PullPoint | RCP+, WS-Discovery | bdherouville (MIT) |
| Bosch Smart Home Gen 2 | B (RTSPS) / D (Gen 1) | `rtsps://{host}:9554/rtsp_tunnel?…` | H.264 + AAC | no | cloud | none known | Bosch docs (CC BY-NC-ND, facts only) |
| Vivotek | B | `/live.sdp`, `/live2.sdp` | H.264 (old specs) | S/T/G/M | ONVIF | WS-Discovery; OUI 00:02:D1 | libpyvivotek is GPL-3.0 |
| Mobotix 7 / Mx6 / MOVE | B / C | `/stream/onvif-default0`, `/mobotix.h264`, MOVE `/stream1` | MxPEG live; H.264 ONVIF | off, own user | EventStream, ONVIF | Bonjour | kvaster/mobell (Apache-2.0) |
| i-PRO (Panasonic) | B / C | `/MediaInput/stream_1`, `stream_2` | H.265 / unverified | on after the first admin | ONVIF, CGI | WS-Discovery | i-PRO examples (Apache-2.0) |
| Avigilon, Pelco, Sony, Honeywell, ACTi, GeoVision, Arecont | B | see sections | unverified | conformant | ONVIF | WS-Discovery; OUIs | iSpy (facts only) |
| Verkada | D | none (cloud HLS) | HEVC | – | cloud | – | – |
| Cisco Meraki MV | B (live) | `:9000/live` after a cloud toggle | H.264 (unverified) | none | none | cloud-managed | Meraki docs |
| Ubiquiti UniFi Protect | B / C | console `rtsp://{console}:7447/{token}` | H.264 "Standard" | none | Integration API websocket | UDP 10001 | uiprotect (MIT), unifi-protect (ISC) |
| TP-Link VIGI | A / B / C | `/stream1`, `/stream2`; NVR `/live/{ch}/{1\|2}/avm` | H.265+ / H.264 | S/T/G | ONVIF `TPSmartEvent`; OpenAPI | WS-Discovery, ODP | VIGICam (MIT) |
| TP-Link Tapo (wired) | B | `/stream1`, `/stream2` (dual lens `stream6`), ONVIF :2020, after a Camera Account | H.264 (some 2K: H.265); PCMA | on | ONVIF; IsPeople/IsVehicle/IsPet items | 443+554+2020+8800 | go2rtc `tapo` (MIT), pytapo (MIT) |
| Tapo battery / hub children; Kasa | C | encrypted stream on 8800; Kasa `:19443` | H.264 | – | detection logs | UDP 20002 | go2rtc (MIT); python-kasa is GPL-3.0 |
| Uniview | A / C | `/media/video1`, `video2`; NVR `/unicast/c{ch}/s{0\|1}/live` | unverified | on | LAPI push | WS-Discovery | plugin-uniview (Apache-2.0) |
| Milesight | A / C | `/main`, `/sub`; NVR `/ch_{1\|4}{ch0:02}` | unverified | on | ONVIF, HTTP push | WS-Discovery, Bonjour | ex_nvr (Apache-2.0) |
| Grandstream, Digital Watchdog, IDIS, Sunell, Tiandy | A / B | see sections | mostly H.264 | conformant | ONVIF | WS-Discovery | vendor docs |
| Wyze Cam v3, Pan v3 (RTSP firmware) | B | `/stream0`, `/stream1`; turn RTSPS (322) off | H.264 (unverified) | none | none | Wyze OUIs | Wyze RTSP page |
| Wyze TUTK models | C | TUTK + DTLS with a cloud key | H.264 | – | – | UDP 32761 | go2rtc (MIT); bridges are AGPL |
| eufy wired cameras | B | `/live0` with the app's generated login | unverified | none | cloud | UDP 32108 | eufy-sdk (Apache-2.0) |
| eufy HomeBase cameras | B (limited) | HomeBase `/live{n}`, one at a time | unverified | none | cloud | – | eufy-sdk (Apache-2.0) |
| Aqara G5 Pro, G100, G410, G400, G350 | B | `:8554/ch1`…`ch3` after RTSP LAN Preview | H.264 + AAC | none | HomeKit / Matter | mDNS `_aqara._tcp` | absent42 (MIT) |
| Xiaomi Mi Home, IMILAB | C / D | "miss" with a cloud key on every connect; EC6: ONVIF | H.265 | – | cloud | CS2 UDP 32108 | go2rtc `xiaomi` (MIT) |
| Foscam | A / C | `:88` or `:554` `/videoMain`, `/videoSub` | H.264 | self-claim; off | CGI polling | port 88 | go2rtc (MIT); libpyfoscamcgi is GPL-3.0 |
| Swann recorders | A / D | `/ch{ch:02}/{0\|1}` | H.264 | varies | cloud | OUI BC:51:FE | swann_dvr (no licence, facts only) |
| Night Owl H5 recorders | B / D | `/ch{ch:02}/{0\|1}` | H.264 or H.265 / H.264 | self-claim | cloud | OUI 54:2B:57 | CC0 camera list |
| Xiongmai XMEye / iCSee and OEMs | A / C | `/user=…&password=…&channel={ch}&stream=0.sdp?real_stream`; ONVIF :8899 | H.264 or H.265 | self-claim | DVRIP 34567 | UDP 34569; `uc-httpd` | go2rtc `dvrip` (MIT), python-dvr (MIT) |
| Sricam / SriHome | A / D | `/1/h264major`, `/1/h264minor` | H.264 | self-claim | DVRIP | `uc-httpd` | go2rtc (MIT) |
| Hichip / CamHi (ieGeek, Ctronics, INSTAR) | A / B | `/11`, `/12` | H.264 (4K: H.265) | :8080 (ieGeek) | unverified | `/cgi-bin/hi3510/` | ha-hi3510 (MIT) |
| Tuya / Smart Life OEMs | D (B with the ONVIF switch) | `:8554/stream0`, `stream1` | 1080p H.264, 2K+ H.265 | after the switch | Tuya LAN with a cloud key | UDP 6666/6667/7000 | tinytuya (MIT) |
| V380, Yoosee, Arenti | B (unverified) | `/live/ch00_1`; `/onvif1`; `:8554/Streaming/Channels/101` | H.264 | :8899; :5000 | – | UDP 10008 (V380) | prsyahmi/v380 (MIT) |
| SwitchBot (new cameras) | B | `/live0`, `/live1` after a Camera Account | unverified | :2020 | ONVIF motion | ONVIF | vendor docs |
| Zosi, Hiseeu, SV3C, Vstarcam, Wansview | A / B | see sections | H.264 | self-claim | none | various | ha-hi3510 (MIT) |
| D-Link DCS | A / B | `/live1.sdp`, `/live2.sdp` | H.264 + AAC | conformant, on | ONVIF | NIPCA `/common/info.cgi` | – |
| Reolink | A / C | native driver (Baichuan + HTTPS) | H.265 (8 MP+) / H.264 | Profile T, off by default | Baichuan | port 9000 | reolink_aio (MIT) |
| Thingino, OpenIPC, yi-hack, Dafang Hacks | A | `/ch0`, `/stream=0`, `/ch0_0.h264`, `/unicast` | H.264 | on | ONVIF | WS-Discovery | protocol only |
| Ring, Nest, Arlo, Blink, SimpliSafe, ADT, Canary | D | cloud only | – | – | cloud | – | – |
| HomeKit cameras (Eve, Logitech, ecobee, Aqara G2H/G3) | C | HAP pairing + SRTP; must leave Apple Home | H.264 | – | HAP | `_hap._tcp` | aiohomekit (Apache-2.0) |
| Matter cameras | C | Matter 1.5 WebRTC, multi-admin (the hub's `matter` driver, ADR 0063: built on rs-matter, not yet tried on a real camera) | H.264 + Opus mandatory | – | motion zones | `_matterc._udp` | rs-matter (Apache-2.0) |

## Brands

Each brand's essentials, and its presets in the catalog (`id`). Paths are
templates: `{host}`, `{port}`, `{ch}` (a channel from 1), `{ch0}` (from
0), `{ch:02}` (two digits).

### Hikvision

- RTSP on by default with the admin login: `/Streaming/Channels/{ch}01`
  (main), `{ch}02` (sub), `{ch}03` (third). Recorders number IP channels
  1..N; hybrid DVRs after their analog ones (community). Older firmware
  (before V5.3): `/h264/ch{ch}/main/av_stream`, default `admin`/`12345`
  (community).
- No default password since about V5.3: the camera must be activated
  (SADP or the web page). 5 wrong logins lock the client's address for
  30 minutes.
- ONVIF off since V5.5.0; it has its own users and wants "Digest &
  ws-username token". Snapshot: `/ISAPI/Streaming/channels/{ch}01/picture`.
- Events: ISAPI `alertStream` (multipart XML, `detectionTarget`
  human/vehicle). Audio G.711 µ-law. The SDP's `profile-level-id` can
  disagree with the SPS.
- HiWatch (`HWI-`, `HWN-`), HiLook (`IPC-`, `NVR-`) and Prama are the
  same firmware; LTS Platinum (`CMIP`, OUI 14:2F:FD) too.
- Presets: `hikvision`, `hikvision-nvr`, `hikvision-legacy`,
  `lts-platinum` (see LTS), `annke` (see Annke).
- Sources: [pyHik](https://github.com/mezz64/pyHik) (MIT),
  [hikvision-tooling `internal/sadp`](https://github.com/cameronnewman/hikvision-tooling) (MIT),
  [hiktools](https://hiktools.readthedocs.io/en/latest/sadp.html) (MIT),
  [Frigate camera notes](https://docs.frigate.video/configuration/camera_specific/) (MIT),
  [Hikvision's ONVIF bulletin](https://legacy.hikvision.com/sites/default/files/tech_bulletin_-_enabling_onvif.pdf).

### Annke

- Hikvision-made lines (C500, C800/I91BM, N46PCK, N48PAW) use Hikvision's
  paths and behaviour; the C800 sends H.265 only. Other lines answer
  `Server: MWS 0.01` (unlisted: paths unknown). Not an ONVIF member.
- Presets: `annke`, `annke-other` (unlisted).
- Sources: [hikvision_next](https://github.com/maciej-or/hikvision_next) (no licence, facts only), Frigate.

### LTS

- Platinum (CMIP/PTZIP) is Hikvision firmware; VSIP is Uniview; LX other.
- Preset: `lts-platinum`.

### Interlogix

- TruVision (now KGS / Aritech): ONVIF-conformant; RTSP paths unverified
  (unlisted, use ONVIF).
- Preset: `interlogix-truvision` (unlisted).

### Ezviz

- Hikvision's consumer brand. RTSP is off: Ezviz app → LAN Live View →
  Local Service Settings → RTSP; some models switch it off at reboot.
  Paths `/Streaming/Channels/101`, `102`; user `admin`, password the
  6-letter verification code on the label.
- 2K+ models often H.265; audio AAC. Events and settings are cloud only.
- Preset: `ezviz`. Source: [pyEzvizApi](https://github.com/RenierM26/pyEzvizApi) (Apache-2.0).

### Dahua

- `/cam/realmonitor?channel={ch}&subtype=0` (main), `1` (sub), `2`
  (third); never call `mjpg/video.cgi`, which flips the sub stream to
  MJPEG. Recorders: `channel=N` on the recorder's address.
- Own ONVIF user list; lockout about 30 minutes (3 tries in the spec's
  example). Audio G.711 A-law.
- Rich HTTP API (CGI), public through Amcrest (V3.26): `eventManager.cgi
  ?action=attach`, `configManager.cgi` (Encode, codec switch), PTZ,
  lights, sirens. The hub's native driver uses it (ADR 0054).
- DHIP discovery on UDP 37810: the JSON must sit behind a 32-byte header
  (bare JSON gets no reply), as rroller/dahua measured.
- Presets: `dahua`, `dahua-nvr`, `dahua-vto` (native `dahua`).
- Sources: [rroller/dahua](https://github.com/rroller/dahua) (MIT except
  `rpc2.py` and `vto.py`), Dahua HTTP API V3.26 (copyright, facts only).

### Amcrest

- Dahua firmware. H.264 by default on 2–5 MP, H.265 on 4K/12 MP. Snapshot
  `/cgi-bin/snapshot.cgi?channel=1`. Doorbells (AD110, AD410): one talk
  back-channel.
- Presets: `amcrest`, `amcrest-nvr`, `amcrest-doorbell` (native `dahua`).
- python-amcrest is GPL-2.0: never copied.

### Lorex

- Dahua-made kits and cameras (about 2018–2025): Dahua path with
  `channel={ch}`, the recorder's login (not the Lorex account). Older
  FLIR-era recorders: `/ch{ch:02}/0`, `/1` (community). Lorex Connect
  (2025–): ONVIF-conformant, not Dahua firmware, RTSP unknown.
- Presets: `lorex` (native `dahua`), `lorex-legacy`, `lorex-connect`
  (unlisted).

### EmpireTech

- Dahua OEM, also sold as Loryta. Preset: `empiretech` (native `dahua`).

### IC Realtime

- Dahua-made ICIP/IPEL models; newer lines unknown. Preset: `ic-realtime`
  (native `dahua`).

### Q-See

- Defunct 2019; Dahua-made models use Dahua's paths. Preset: `q-see`
  (native `dahua`).

### Imou

- Dahua's consumer brand (Hangzhou Huacheng). Mains cameras: Dahua path,
  `admin` and the device password (or the label's Safety Code on older
  units); some app versions have an ONVIF/RTSP switch. Often H.265 main.
  Battery (Cell) models are cloud only.
- Preset: `imou` (native `dahua` where its CGI answers).

### Axis

- `/axis-media/media.amp?videocodec=h264` (`&resolution=640x360` for a
  smaller one). The first admin is made at first login; no ONVIF until an
  ONVIF account exists. VAPIX is public.
- Preset: `axis`. Source: [Kane610/axis](https://github.com/Kane610/axis) (MIT).

### Hanwha Vision

- Wisenet / Samsung Techwin. Cameras `/profile2/media.smp` (profile 1 is
  MJPEG), `/profile3`; multi-sensor `/{ch0}/profile2/media.smp`;
  recorders `rtsp://{host}:558/LiveChannel/{ch0}/media.smp/ProfileUsage=…`;
  DVRs `:4524/{ch0}`. ONVIF on. Lockout 5 tries, 30 s.
- Presets: `hanwha`, `hanwha-multisensor`, `hanwha-nvr`, `hanwha-dvr`.

### Bosch

- CPP4–CPP7.3 and CPP14: `/?inst=1`, `/?inst=2`, the `service` account
  (ONVIF only accepts it, with UsernameToken). INTEOX (CPP13) on firmware
  ≥ 8.90 ships with HTTP 80, RTSP 554 and RCP+ off: turn RTSP on under
  Network Access, or use RTSPS on 9554.
- Presets: `bosch`, `bosch-inteox`. Bosch's local API docs are CC
  BY-NC-ND: facts only.

### Bosch Smart Home

- Eyes Outdoor II / Indoor II (Gen 2, fw ≥ 9.40.105) with the local data
  interface: `rtsps://{host}:9554/rtsp_tunnel?line=1&inst=1`, user
  `localuser`. RTSPS only: the hub plays it (ADR 0055); unlisted, because
  Bosch's docs are CC BY-NC-ND. Gen 1 is cloud only.
- Preset: `bosch-smart-home` (unlisted).

### Vivotek

- `/live.sdp`, `/live2.sdp` (community), user `root`. Multi-sensor
  `/live{ch}s1.sdp` (unverified, unlisted). libpyvivotek is GPL-3.0.
- Presets: `vivotek`, `vivotek-multichannel` (unlisted).

### Mobotix

- MOBOTIX 7 and Mx6 ≥ 5.4.0.44: Integration Protocols → ONVIF on and an
  ONVIF user, then `/stream/onvif-default0`, `1`. Older Mx6:
  `/mobotix.h264`. Mx4/Mx5: MxPEG only (unlisted). MOVE (an ODM line):
  `/stream1`, `/stream2`, ONVIF on, user `ADMIN`.
- Presets: `mobotix`, `mobotix-mx6`, `mobotix-mx5` (unlisted),
  `mobotix-move`.

### i-PRO

- Panasonic's former security business. Register the first admin (web
  page) before ONVIF answers. `/MediaInput/stream_1` (H.265 by default),
  `/MediaInput/stream_2`.
- Presets: `i-pro`, and under Panasonic: `panasonic-i-pro`.

### Panasonic

- Older WV H.264 models: `/MediaInput/h264`, `/MediaInput/h264/stream_2`
  (community). PM- (Middle East & Africa, 2025) unverified.
- Presets: `panasonic-i-pro`, `panasonic-h264`, `panasonic-pm` (unlisted).

### Advidia

- i-PRO Americas' line; paths unknown (unlisted). Preset: `advidia`.

### Avigilon

- `/defaultPrimary?streamType=u`, `/defaultSecondary?streamType=u`. The
  first admin is made at first login (12+ characters) since 2020.
- Preset: `avigilon`.

### Pelco

- Older Sarix: `/stream1`, `/stream2` (community). Preset: `pelco`.

### Sony

- Legacy SNC: `/media/video1`, `/media/video2` (community). Preset: `sony`.

### Verkada

- Cloud only (D). Preset: `verkada` (unlisted).

### Cisco Meraki

- MV cameras serve `rtsp://{host}:9000/live` after "External RTSP" is turned
  on in Meraki's cloud dashboard; unlisted, because the switch is only in
  Meraki's cloud (rule 1, local first). Port 9000 is also Reolink's.
- Preset: `meraki` (unlisted).

### Honeywell

- OEM hardware; Dahua-style `/cam/realmonitor…` on some lines
  (community). Preset: `honeywell` (native `dahua` where it answers).

### Arecont Vision

- Legacy `/h264.sdp?res=full|half` (unverified). Preset: `arecont`
  (unlisted).

### ACTi

- `rtsp://{host}:7070/stream1`, `stream2` (community). Preset: `acti`.

### GeoVision

- `rtsp://{host}:8554/CH001.sdp`, `CH002.sdp` (community). Preset:
  `geovision`.

### Ubiquiti UniFi

- Protect cameras have no ONVIF. Protect → camera → Advanced → RTSP: turn
  on High and Medium/Low and copy the link,
  `rtsps://{console}:7441/{token}?enableSrtp`; the same stream is plain
  RTSP at `rtsp://{console}:7447/{token}`; the hub keeps RTSPS and falls back to 7447 (ADR 0055). The token
  is the credential. Set encoding to "Standard" (H.264).
- The Integration API (local API key) has typed events (person, vehicle,
  animal, package, plate, face, ring), presets, sirens and talk.
- Standalone G3 mode: `/s0`, `/s2` (unverified, sources disagree).
- Presets: `unifi-protect` (the hub's `unifi` driver with the console's
  API key, ADR 0056), `unifi-protect-link` (paste one camera's link),
  `unifi-standalone` (unlisted). Sources: [uiprotect](https://github.com/uilibs/uiprotect)
  (MIT), [unifi-protect](https://github.com/hjdhjd/unifi-protect) (ISC).

### TP-Link VIGI

- Cameras: `/stream1` (H.265+ by default), `/stream2` (H.264); set H.264
  and Smart Coding off for the main stream. ONVIF on port 80 (2020 on old
  firmware); Media1 has no snapshot URI. Recorders:
  `/live/{ch}/1/avm`, `/live/{ch}/2/avm`.
- Presets: `tplink-vigi`, `tplink-vigi-nvr`. Source: the VIGI OpenAPI PDF,
  [VIGICam](https://github.com/steveAbratt/VIGICam) (MIT).

### TP-Link Tapo

- Wired cameras and doorbells: Tapo app → Advanced Settings → Camera
  Account (6–32 characters, no symbols); use it, not the TP-Link ID.
  `/stream1`, `/stream2` (dual lens: `stream6`, `stream7`), ONVIF on 2020
  with the same account. At most 3 local viewers; with Tapo Care, the
  card and NVR/ONVIF all on, RTSP and ONVIF switch off silently.
- Some 2025–26 2K firmware moved the main stream to H.265 (C222, C212,
  D225). Person, vehicle and pet are in ONVIF item names. Doorbells need
  always-on wiring. Mercusys is the same family.
- Battery cameras, hub children and talk need Tapo's own encrypted stream
  (C).
- Presets: `tapo`, `tapo-dual-lens`, `tapo-doorbell`, `mercusys`.
- Sources: [Tapo FAQ 34](https://www.tapo.com/en/faq/34/),
  [FAQ 724](https://www.tapo.com/faq/724/), go2rtc (MIT), pytapo (MIT).

### TP-Link Kasa

Added 2026-10-23 (ADR 0079): TP-Link's older camera line (KC100 to
KC420WS, EC60, EC70, the KD110 doorbell), apart from Tapo.

- No RTSP or ONVIF. The local stream: HTTPS on 19443 (a self-signed
  certificate), `GET /https/stream/mixed` with Basic auth of the TP-Link
  account's email and its password in base64 (go2rtc's `kasa`, tested on
  KD110, KC200, KC401, KC420WS, EC71). Some models answer HTTP/1.0 with
  `Transfer-Encoding: chunked`; parts are `--data-boundary--` with
  `video/x-h264` (one access unit) and `audio/g711u` (8 kHz), each with
  `Content-Length` and `X-Timestamp`. `401` for a wrong login, `503`
  while another client watches.
- The EC71 needed RSA key exchange in TLS (go2rtc issue 1172), which
  rustls doesn't offer.
- `get_sysinfo` on TCP 9999 (XOR autokey from 171, a four-byte length;
  softScheck's tplink-smartplug, Apache-2.0): `IOT.IPCAMERA`, the model,
  alias, MAC and `deviceId`.
- Preset: `kasa` (the hub's `kasa` driver). Sources: [go2rtc](https://github.com/AlexxIT/go2rtc)
  `pkg/kasa` (MIT), [tplink-smartplug](https://github.com/softScheck/tplink-smartplug)
  (Apache-2.0); python-kasa (GPL-3.0) not used.

### DoorBird

Added 2026-10-23 (ADR 0080): Bird Home Automation's IP video door
stations (D10x, D11x, D21x, D2101V…), with a documented LAN API.

- The API (`/bha-api/…`, HTTP on 80): a DoorBird user made in the
  DoorBird app (`<6 characters><4 digits>`), Basic or Digest. `401` a
  wrong login, `423` the API locked for a minute after several, `204` a
  right the user lacks (watching, the API-Operator right for events),
  `503` busy; about one connection a second.
- `info.cgi`: firmware, build, MAC, relays, `DEVICE-TYPE`. `image.cgi`: a
  JPEG. `monitor.cgi?ring=doorbell,motionsensor`: a multipart stream
  (`--ioboundary`) of `doorbell:H|L` and `motionsensor:H|L` lines, up to
  eight at once (`509`).
- RTSP on 554: `/mpeg/media.amp` (every model), `/mpeg/720p/media.amp`
  (D10x, D21x from firmware 129), `/mpeg/1080p/media.amp` (D11x); H.264
  without sound. Sound from `audio-receive.cgi` (µ-law, 8 kHz), talk to
  `audio-transmit.cgi` (`audio/basic`, one talker).
- Never for Camstead: `open-door.cgi` (the relays), `restart.cgi`,
  `sip.cgi`, the schedules. `history.cgi` needs DoorBird's cloud.
- mDNS `_axis-video._tcp`; OUI `1C:CA:E3`.
- Preset: `doorbird` (the hub's `doorbird` driver). Sources: DoorBird's
  [LAN API](https://www.doorbird.com/api) (proprietary; facts only),
  [doorbirdpy](https://github.com/klikini/doorbirdpy) (MIT), go2rtc's
  `pkg/doorbird` (MIT).

### ESeeCloud and dvr163

Added 2026-10-23 (ADR 0081): white-label DVRs, NVRs and cameras whose
apps are ESeeCloud (eseecloud.com) or dvr163 (help.dvr163.com), many on
JUAN boards, which watch through a "bubble" stream.

- `GET /bubble/live?ch=0&stream=0 HTTP/1.1` on the device's HTTP port
  (80; go2rtc's example uses 34567), answered `200`, `video/bubble`, then
  an XML of the inputs (`vin`) and each one's streams (`name="720p.264"`,
  `size`), up to 1024 bytes, padded with `#` by some.
- Frames: `0xAA`, a big-endian length, a kind, a ticket, the payload. The
  login (kind 0) carries the user and password in plain text, 20 bytes
  each (admin by default); its answer's byte 8 says whether it was right.
  A stream is opened by channel and stream (kind `0x0A`, little-endian).
  Media (kind 1): Annex B frames (H.264 or H.265), G.711 A-law sound
  after a 36-byte header naming its codec. Kind 8: too many viewers.
- No events or pictures known over it; some of these devices also answer
  RTSP or ONVIF, not used here.
- Preset: `eseecloud` (the hub's `bubble` driver). Source: go2rtc's
  [pkg/bubble](https://github.com/AlexxIT/go2rtc/tree/master/pkg/bubble)
  (MIT). The C file it cites (lynch-git's `bubble.c`) has no licence: not
  read.
- **The newer stream** (added 2026-10-23, ADR 0090; go2rtc's
  [pkg/eseecloud](https://github.com/AlexxIT/go2rtc/tree/master/pkg/eseecloud),
  MIT; [issue 1690](https://github.com/AlexxIT/go2rtc/issues/1690)): newer
  ESeeCloud cameras answer `GET /livestream/11` (main, 4K H.265 in the
  issue) and `/12` (sub) with the login as Basic auth (`admin:` →
  `YWRtaW46`; `401` without), a description of the tracks
  (`m=video 96 H265/90000`, `m=audio … G711/8000`) ending in an empty line,
  then `$`, three bytes, a 32-bit size and an RTP packet whose payload is
  a whole Annex B frame or A-law, stamped in microseconds. Their picture:
  `/snapshot?auth=<base64 of user:password>`. The same camera answered
  RTSP at `/ch0_0.264` (H.265, PCMA) and ONVIF on 8888.

### GoPro

Added 2026-10-23 (ADR 0091): action cameras, plugged into the hub by USB
(or the hub on the camera's own Wi-Fi).

- Over USB the camera is a network device (NCM) at `172.2X.1YZ.51:8080`,
  XYZ the serial's last three digits; the host gets an address on that
  /24. On its own Wi-Fi (an access point turned on over Bluetooth, one
  client at a time) at `10.5.5.9:8080`. No login either way.
- The Open GoPro HTTP API (HTTP 2.0 spec): `/gopro/webcam/status`
  (`{status, error}`: 0 off, 1 idle, 2 high-power preview, 3 low-power),
  `/gopro/webcam/start` (`res`, `fov`, `port` (not HERO9, HERO10, HERO11
  Mini), `protocol=TS|RTSP` (HERO12 and later; RTSP at
  `rtsp://<ip>:554/live`)), `/stop`, `/exit`, `/gopro/camera/stream/start`
  (the preview, H.265 on HERO13), `/gopro/camera/keep_alive` (every 3 s),
  `/gopro/camera/info` (model, serial, firmware; HERO12 and later). The
  stream is MPEG-TS over UDP to the asker, port 8554 by default. `501` for
  a call the model doesn't have; HERO13's firmware 01.10.00 answers `500`
  to the webcam's calls. No sound in the webcam or preview streams. Wired
  USB Control must be off for the webcam.
- The camera on the home network (COHN, HERO12, HERO13, MAX 2): HTTPS
  with Basic auth and the camera's own root certificate, provisioned over
  Bluetooth; whether the webcam or preview streams over it isn't
  documented. Not built.
- Licences: go2rtc's [pkg/gopro](https://github.com/AlexxIT/go2rtc/tree/master/pkg/gopro)
  (MIT). The [OpenGoPro](https://github.com/gopro/OpenGoPro) repository is
  no longer MIT as a whole since 2025-02 (only its Python and Kotlin SDK
  folders are): the spec is read for facts only.
- Preset: `gopro` (the hub's `gopro` driver, `noLogin`).

### Creality

Added 2026-10-23 (ADR 0093): 3D printers whose camera service the hub
reaches on the LAN.

- The K2 series (K2, K2 Plus, K2 Pro) runs Creality's own `webrtc_local`
  (not Klipper's) on port 8000 (go2rtc's
  [issue 1600](https://github.com/AlexxIT/go2rtc/issues/1600)): its page at
  `/` builds a complete offer and `POST`s it to `/call/webrtc_local` as
  base64 of `{"type":"offer","sdp":…}` (`Content-Type: plain/text`); the
  answer comes back the same way. Video (H.264) only, no login. The
  answer's first video codec isn't the one sent and it carries a second
  `fmtp` with `x-google` parameters: go2rtc takes both out.
- Other Creality printers (K1, Ender with the Nebula camera) serve MJPEG.
- Source: go2rtc's [client_creality.go](https://github.com/AlexxIT/go2rtc/blob/master/internal/webrtc/client_creality.go)
  (MIT). Preset: `creality` (the hub's `creality` driver, `noLogin`;
  `community`: one owner's report).

### Uniview

- `/media/video1`, `video2`, `video3`; recorders
  `/unicast/c{ch}/s{0|1}/live` (community). Lockout 6 tries, 10 min.
  LAPI pushes person, vehicle and face.
- Presets: `uniview`, `uniview-nvr`.

### Milesight

- `/main`, `/sub`, `/third`; recorders `/ch_1{ch0:02}` (main),
  `/ch_4{ch0:02}` (sub). ONVIF on. LPR and VCA over HTTP.
- Presets: `milesight`, `milesight-nvr`.

### Grandstream

- GSC36xx and older GXV: `/0` (main), `/4` (sub). Lockout 5 tries, 5 min.
- Presets: `grandstream`, `grandstream-gxv`.

### Digital Watchdog

- MEGApix: `/profile1`, `/profile2`; V-Class has a separate ONVIF login.
  DW Spectrum restreams at `rtsp://{host}:7001/{camera id}?stream=0|1`:
  paste the link.
- Presets: `digital-watchdog`, `dw-spectrum` (paste the link).

### IDIS

- DirectIP cameras must be switched to ONVIF first; `/trackID=1`, `2`;
  recorders `/trackID={ch}&streamID=1|2`.
- Presets: `idis`, `idis-nvr`.

### Sunell

- `/snl/live/1/1`, `/snl/live/1/2`; recorders `/{ch}/1`, `/{ch}/2`. ONVIF's
  manufacturer reads "IPCamera" (too generic to match).
- Presets: `sunell`, `sunell-nvr`.

### Tiandy

- `/1`, `/2`; recorders `/{ch}/1`, `/{ch}/2` (community; research, not
  docs). On the US Entity List.
- Presets: `tiandy`, `tiandy-nvr`.

### Foscam

- RTSP on the HTTP port 88 on most models (`/videoMain`, `/videoSub`), on
  554 on 13 others; the hub tries 88, then 554. Newer firmware wants ONVIF
  switched on (web page → Network → ONVIF) before RTSP answers. Snapshots
  and PTZ go through `CGIProxy.fcgi` with the login in the query.
- Preset: `foscam`. libpyfoscamcgi (Home Assistant's) is GPL-3.0: never
  copied.

### Swann

- Recorders: `/ch{ch:02}/0`, `/1` after turning RTSP on in the recorder's
  menu. Wi-Fi app cameras are cloud only.
- Preset: `swann`.

### Night Owl

- H5 recorders: `/ch{ch:02}/0`, `/1` after turning RTSP on. Older
  recorders `/ch{ch0}_0.264` (unverified, unlisted). Wi-Fi and doorbell
  models are cloud only.
- Presets: `night-owl`, `night-owl-legacy` (unlisted).

### Sricam

- Xiongmai/Jufeng platform (SriHome app): `/1/h264major`, `/1/h264minor`.
- Preset: `sricam`.

### Xiongmai

- The white-label XMEye / iCSee / NetSurveillance boards (Besder, Jooan,
  Floureon, Hiseeu kits…). RTSP wants the login in the path:
  `/user={user}&password={pass}&channel={ch}&stream=0.sdp?real_stream`
  (`stream=1` for the sub). ONVIF on 8899 hands out the same kind of link.
  The factory password is often empty: set one in the app first; turn
  the XMEye cloud off (`NetWork.Nat`).
- DVR-IP on TCP 34567 (go2rtc and python-dvr, MIT) has events, PTZ and
  the codec switch.
- Preset: `xiongmai` (a login in the path, kept as placeholders).

### ANRAN

- CamHi / Xiongmai family on many models; app-only and solar models have
  no RTSP. Paths unverified (unlisted).

### Hiseeu

- Standalone 4K cameras serve RTSP on port 80: `/live/main`, `/live/sub`.
  Its NVR kits are Xiongmai.
- Preset: `hiseeu`.

### SV3C

- Hi3510 boards: `/stream0`, `/stream1`; realm `hi3510`.
- Preset: `sv3c`.

### VStarcam

- Eye4 app; RTSP on port 10554: `/tcp/av0_0`, `/tcp/av0_1`.
- Preset: `vstarcam`.

### Wansview

- Wansview Cloud app (also Galayou): Local Application → ONVIF on, and a
  Local Account for Camstead; `/live/ch0`, `/live/ch1`. NCM (Hi3510):
  `/11`, `/12`. CVE-2025-9983: the Galayou G2 doesn't check RTSP logins.
- Presets: `wansview`, `wansview-ncm`.

### D-Link

- DCS: `/live1.sdp`, `/live2.sdp`; ONVIF-conformant models have ONVIF on.
  mydlink-locked models (DCS-8000LH v2…) have no local stream.
- Preset: `dlink`.

### Reolink

- The hub's own driver (Baichuan on 9000 and HTTPS, ADR 0017, 0024). The
  catalog lists it so the brand list finds it.
- Preset: `reolink` (driver `reolink`).

### Wyze

- Official RTSP firmware since February 2026 on Cam v3 and Pan v3 (v4 in
  beta): app → Advanced Settings → RTSP → Set Up; RTSPS on 322 is the
  default (the hub plays it, ADR 0055; plain RTSP on 554 once it's turned
  off). `/stream0`, `/stream1`. The withdrawn 2020 beta served
  `/live`. Other models are TUTK (C) or cloud only (D).
- TUTK (C): go2rtc has an open, pure-Go TUTK (MIT, v1.9.14), but it needs
  DTLS with an ECDHE-PSK ChaCha20 suite (0xCCAC) and a Wyze developer key;
  not built (ADR 0060).
- Presets: `wyze`, `wyze-legacy`. Source: [Wyze's RTSP page](https://wyze-beta.s3.us-west-2.amazonaws.com/rtsp.html).
- Through Wyze's cloud (2026-10-23, ADR 0070): the `wyze-cloud` preset and
  the hub's `wyze` driver sign in with the owner's developer API key and
  play live video over the Kinesis Video Streams channel Wyze's
  `get-streams` signs, as Wyze's web viewer does (all but the Cam v1 and
  Pan v4).

### eufy

- Wired cameras: eufy app → Storage → NAS (RTSP): the app shows a link
  with a generated 16-character login (new each time RTSP is switched),
  `rtsp://{user}:{pass}@{host}:554/live0`. HomeBase cameras:
  `/live{n}`, one camera at a time, only during live view or an event.
- Presets: `eufy`, `eufy-homebase` (paste the link); `eufy-p2p`
  (2026-10-21, ADR 0060: eufy's P2P with the account's keys, an
  opt-in). Source: [eufy-sdk](https://github.com/mega-yfue/eufy-sdk)
  (Apache-2.0).

### Google Nest

- No local video Camstead can reach (D): Google's official Smart Device
  Management (SDM) API through Device Access is the one way in, every
  call through Google's cloud. Newer cameras and doorbells stream over
  WebRTC (H.264, Opus), older ones (Nest Cam IQ, Nest Cam Indoor and
  Outdoor, Nest Hello, Nest Hub Max) over RTSPS on Google's servers
  (H.264, AAC); streams last 5 minutes and are extended. Events through
  Cloud Pub/Sub; event images for the older ones only; no talk-back.
  Sandbox projects are for personal use (US$5 once, 25 users across 5
  homes); Google isn't taking commercial applications (2026-10).
- Preset: `nest` (2026-10-22, ADR 0064: the hub's `nest` driver with the
  owner's own Device Access project, OAuth client and Pub/Sub
  subscription; live video through Google's servers only once the owner
  turns it on per camera). Sources: [Device Access](https://developers.google.com/nest/device-access)
  (Google's documentation), [Home Assistant's Nest integration](https://www.home-assistant.io/integrations/nest/),
  [python-google-nest-sdm](https://github.com/allenporter/python-google-nest-sdm)
  (Apache-2.0).

### Ring

- No local video at all (D): no RTSP, ONVIF, local API, HomeKit or
  Matter; every client (Ring's app, ring-client-api behind Homebridge and
  Scrypted, go2rtc) gets live video from Ring's cloud over WebRTC
  (`api.prod.signalling.ring.devices.a2z.com`), after Ring's OAuth with a
  two-step code. Ring's Partner API (2025) is cloud too, with a
  watermark and 30/60 s sessions. E2EE devices answer no third party.
- Preset: `ring` (2026-10-21, ADR 0061: the hub's `ring` driver signs in
  to the account; live video through Ring's servers only once the owner
  turns it on per camera). Sources: [ring-client-api](https://github.com/dgreif/ring)
  (MIT), go2rtc's [`pkg/ring`](https://github.com/AlexxIT/go2rtc/tree/master/pkg/ring)
  (MIT); python-ring-doorbell is LGPL-3.0: not used.

### Aqara

- G5 Pro, G100, G410 (wired), G400, G350: Aqara Home → RTSP LAN Preview,
  then `:8554/ch1` (high), `ch2`, `ch3` (low), with a 3-character
  generated login (weak: warn). H.264 + AAC. Early G5 Pro firmware:
  `/1520p`, `/360p`. G2H, G3, G4 are HomeKit only.
- Presets: `aqara`, `aqara-g5pro-2025`; `aqara-homekit` (G2H, G3, G4 through
  HomeKit, ADR 0062).

### Xiaomi and IMILAB

- Mi Home cameras speak "miss" with a cloud-signed key on every connect,
  H.265: C/D. IMILAB EC6 Pro: set a password at `https://{host}:54333`,
  then ONVIF (paths unverified, unlisted).
- Presets: `imilab` (unlisted); `xiaomi` (2026-10-21, ADR 0060: CS2
  cameras through Xiaomi's key, an opt-in). The official ha_xiaomi_home is
  non-commercial: not used.

### Tuya and white-label apps

- **Tuya / Smart Life OEMs** (Moes, Nedis, EMOS, HomeMate, LSC…): cloud
  only unless the app shows an ONVIF switch; then `:8554/stream0`,
  `stream1`, user `admin` and the password the app sets. ppstrong
  firmware (LSC): `:8554//Streaming/Channels/101` (the double slash is
  theirs).
- **Hichip / CamHi** (ieGeek, Ctronics, INSTAR HD): `/11`, `/12`, `/13`;
  snapshot `/tmpfs/snap.jpg`.
- **V380** (Macrovideo): `/live/ch00_1` (main), `/live/ch00_0` (sub) on
  older firmware only.
- **Yoosee** (Gwell): `/onvif1`, `/onvif2`, ONVIF on 5000 (unverified).
- **Arenti**: `:8554/Streaming/Channels/101` (unverified).
- **Hubble / Motorola Focus**: `:6667/blinkhd` (unverified).
- Presets: `tuya`, `tuya-ppstrong`, `camhi`, `v380`, `yoosee`, `arenti`,
  `motorola-focus` (the unverified ones unlisted). Sources:
  [tinytuya](https://github.com/jasonacox/tinytuya) (MIT),
  [prsyahmi/v380](https://github.com/prsyahmi/v380) (MIT).

### SwitchBot

- Pan/Tilt Cam Plus 2K/3K, Outdoor Pan Tilt Cam 3K: SwitchBot app → More
  Features → Camera Account; `/live0`, `/live1`, ONVIF on 2020. The Video
  Doorbell's link has its MAC in it (`/{mac}/live1`): paste it. Older
  cameras have no RTSP.
- Re-checked 2026-10-23 (ADR 0097): OpenAPI v1.1 has no stream or picture
  for any camera; no SwitchBot camera is a Matter camera; the AI Hub takes
  RTSP in only. The cloud (Kinesis) route's open client
  (ha-switchbot-kvs-camera, MIT) rests on a client id pySwitchbot says
  came from SwitchBot's Android app and on values built as the app's
  obfuscated code builds them: not used. The older Indoor Cam, Pan/Tilt
  Cam, Pan/Tilt Cam 2K and Outdoor Spotlight Cam run Tuya's SDK inside
  SwitchBot's app.
- Presets: `switchbot`, `switchbot-doorbell` (paste the link).

### Matter

- Matter 1.5 (2025-11) cameras: device types Camera (0x0142) and Video
  Doorbell (0x0143, a Camera endpoint and a Generic Switch); live video
  over WebRTC (the WebRTC Transport Provider cluster, 0x0553; H.264 and
  Opus mandatory), streams and snapshots in Camera AV Stream Management
  (0x0551; Audio, Video and Snapshot features mandatory for a Camera),
  motion zones in Zone Management (0x0550), an optional Occupancy Sensor
  endpoint. The controller hosts the WebRTC Transport Requestor (0x0554)
  for the camera's answer and candidates (connectedhomeip's device
  library and cluster definitions, Apache-2.0).
- Multi-admin: the camera's ecosystem shares it ("pair with another
  app"), which opens a commissioning window and shows a new setup code
  (11 digits and a QR code); another controller joins on its own fabric.
  Discovery `_matterc._udp` (commissionable, subtypes `_L<discriminator>`,
  `_S<short>`) and `_matter._tcp` (operational).
- Shipping by October 2026: Aqara G350; Tapo C260, C560WS, C660 and
  Ezviz C6c 4K certified mid-2026. None of the US ownership leaders.
- rs-matter (Apache-2.0, 0.4.1, 2026-09) has a commissioner, PASE and CASE
  initiators, the camera clusters and a `webrtc_camera` example.
- Preset: `matter` (the hub's `matter` driver, ADR 0063; not yet tried on
  a real camera).

### Open firmware

- **Thingino** (Ingenic boards: Wyze, eufy, Xiaomi, Wansview, Galayou,
  Jooan…): `/ch0`, `/ch1`, snapshot `/image.jpg`, default login
  `thingino`/`thingino` (change it).
- **OpenIPC**: `/stream=0`, `/stream=1`, user `root`.
- **yi-hack** (Yi / Kami): `/ch0_0.h264`, `/ch0_1.h264`; one stream at a
  time on low-RAM models.
- **Dafang Hacks** (Xiaomi Dafang, legacy): `:8554/unicast`.
- Presets: `thingino`, `openipc`, `yi-hack`, `dafang-hacks`.

### HomeKit cameras

Added 2026-10-22 (ADR 0062).

- Apple's HomeKit Accessory Protocol over IP: Eve Cam, Logitech Circle
  View (and its doorbell), Netatmo's smart cameras, ecobee SmartCamera,
  Aqara G2H, G2H Pro, G3 and Doorbell G4, Onvis, and Arlo through its
  base station (a HAP bridge whose cameras are its accessories).
- Found by mDNS `_hap._tcp`: TXT `id` (the pairing id,
  `AA:BB:CC:DD:EE:FF`), `md` model, `ci` category (17 IP camera, 18 video
  doorbell, 2 bridge), `sf` 1 while unpaired, `ff` 1 for Apple's
  authentication chip, `c#` the configuration number. The port often
  changes when the accessory restarts.
- One controller pairing domain: an accessory in Apple Home refuses
  another pair-setup (`kTLVError_Unavailable`); it must be removed from
  Home, or reset, first. 100 failed setup tries lock pairing until a
  reset; a wrong code is `kTLVError_Authentication` at M4.
- Pair-setup: SRP-6a, 3072-bit group, SHA-512, user `Pair-Setup`, the
  code `XXX-XX-XXX` with its dashes; then Ed25519 long-term keys
  exchanged under ChaCha20-Poly1305. Pair-verify: X25519 per connection.
  Implementations differ where SRP values have a leading zero byte
  (Apple's ADK pads `A` in `M2`; HAP-python drops a leading zero of `K`).
- Streaming: the Camera RTP Stream Management service (`0x110`):
  supported video (H.264 profiles, levels, sizes), audio (Opus and
  AAC-ELD on most; iOS uses no other) and SRTP suites; `SetupEndpoints`
  exchanges addresses, ports and SRTP keys; `SelectedRTPStreamConfiguration`
  starts and ends. Cameras end a stream when its controller's connection
  closes, and expect RTCP reports. Usually two simultaneous streams.
- Snapshots: `POST /resource`. Motion: Motion Sensor (`0x85`),
  Motion Detected events; doorbell: Doorbell (`0x121`), Programmable
  Switch Event.
- The setup payload on labels: `X-HM://` and nine base-36 characters
  (version, category, flags, the 27-bit code) and a 4-character setup id.
- Presets: `homekit`, and lines under each maker: `eve-homekit`,
  `logitech-homekit`, `netatmo-homekit`, `ecobee-homekit`, `arlo-homekit`,
  `aqara-homekit`. Sources:
  [go2rtc](https://github.com/AlexxIT/go2rtc) `pkg/hap`, `pkg/homekit`
  (MIT), [HAP-python](https://github.com/ikalchev/HAP-python)
  (Apache-2.0), [HAP-NodeJS](https://github.com/homebridge/HAP-NodeJS)
  (Apache-2.0), [HomeKitADK](https://github.com/apple/HomeKitADK)
  (Apache-2.0), Apple's HAP specification (non-commercial version) for
  facts only.

### Home Assistant

Added 2026-10-23 (ADR 0074, 0075): a bridge, the owner's own server that
already reaches its cameras, whatever their brand.

- Long-lived access tokens (Profile, Security; JWT, ten years). REST
  with `Authorization: Bearer`; the WebSocket API at `/api/websocket`:
  `auth_required` (with `ha_version`), then `auth` with the token,
  `auth_ok` or `auth_invalid` and a closed socket. Reading
  `auth_required` and closing is no failed login. Every failed login
  makes a "Login attempt failed" notification; with
  `login_attempts_threshold` set (off by default) the address is banned
  (`403` on everything) until `ip_bans.yaml` is edited.
- Cameras: `camera.*` states (`friendly_name`, `supported_features`,
  `STREAM` = 2); `camera/capabilities` says `web_rtc` where Home
  Assistant's go2rtc (in `default_config` since 2024.11; HA OS and the
  container ship it) or the camera itself gives WebRTC.
  `camera/webrtc/offer` subscribes: `session`, `answer` (go2rtc's has no
  candidates), `candidate`s, `error`; the session lives with the
  subscription. go2rtc offers H.264, H.265, Opus, PCMA and PCMU, video
  passed through, AAC turned into Opus. HLS (`camera/stream`, fMP4,
  AAC only) isn't used.
- Snapshots: `GET /api/camera_proxy/<entity>`.
- Sensors: no person or doorbell device class; integrations name them
  (Reolink: `translation_key` `person`, `visitor`). Event entities
  (`event.*`, doorbell class, type `ring`) change state on each event.
  `subscribe_entities` (no admin) gives a snapshot then diffs.
- go2rtc's `hass` source (MIT) uses `camera/web_rtc_offer`, gone since
  2024.11, and `frontend_stream_type`, gone since 2025.6; its handshake
  and complete offer still apply.
- Preset: `home-assistant` (the hub's `homeassistant` driver). Sources:
  [Home Assistant core](https://github.com/home-assistant/core) 2026.10.2
  (Apache-2.0), its [WebSocket API docs](https://developers.home-assistant.io/docs/api/websocket),
  [go2rtc](https://github.com/AlexxIT/go2rtc) `pkg/hass` (MIT).

### Synology Surveillance Station

Added 2026-10-23 (ADR 0074, 0076): a bridge, a NAS recording the owner's
cameras.

- The Web API: `query.cgi`'s `SYNO.API.Info` (no login) says where each
  API lives and its newest version; `SYNO.API.Auth` `login` (version 6,
  `session=SurveillanceStation`, `format=sid`; `entry.cgi` on DSM 7) with
  `account` and `passwd`; calls carry `_sid`. Errors: 400 wrong password,
  401 disabled, 402 no permission, 403/404/406 two-step, 407 blocked
  address (DSM's auto block: ten failures in five minutes by default),
  408–410 password expired, 411 account locked; 105, 106 and 119 a
  session to open again.
- `SYNO.SurveillanceStation.Camera` (version 9): `List` (id, `newName`,
  model, vendor, `status` 1 normal and 7 disabled, `videoCodec` 3 H.264
  and 6 H.265, `audioCodec`, `stream1` resolution and fps),
  `GetLiveViewPath` (`rtspPath`:
  `rtsp://<account>:<stream key>@<NAS>:554/Sms=<id>.unicast`, the key
  valid an hour unless `rtspPathTimeout` says otherwise; the NAS may name
  another of its addresses), `GetSnapshot` (`profileType` 0 high).
- Events: no push in the API for third parties (Action Rules' webhooks
  have no public schema); `SYNO.SurveillanceStation.Recording` `List`
  (version 6) gives recordings with `reason` (1 continuous, 2 motion, 3
  alarm, 7 analytics, 8 edge…) and `recording` true while it lasts.
- Preset: `synology-surveillance` (the hub's `synology` driver). Sources:
  Synology's Surveillance Station Web API (v3.11) and DSM Login Web API
  Guide (facts only), [py-synologydsm-api](https://github.com/mib1185/py-synologydsm-api)
  (MIT), Home Assistant's `synology_dsm` (Apache-2.0).

### Frigate

Added 2026-10-23 (ADR 0074, 0077): a bridge, the open-source NVR.

- Ports: 8971 (authenticated, TLS 1.3 with its own certificate), 5000
  (internal, plain HTTP, no login, treated as admin), 8554 go2rtc's RTSP
  restream, 8555 WebRTC.
- `POST /api/login` `{"user","password"}`: `200` with the `frigate_token`
  cookie (a JWT, a day by default), sent back as `Authorization: Bearer`
  (never refreshed that way); `401 {"message":"Login failed"}`; `404`
  with auth off. A login rate limit is off unless set. `/api/version` is
  public.
- `/api/config`: `cameras.<name>` (`enabled`, `live.streams`: names of
  go2rtc streams, `audio.enabled`, `objects.track`); `go2rtc.streams`,
  `go2rtc.rtsp.listen`, and go2rtc's RTSP `username`/`password`
  (readable by any signed-in user). The restream:
  `rtsp://<frigate>:8554/<stream>`, passed through.
- Events without MQTT: the WebSocket `/ws` (`{"topic","payload"}`;
  `events` with its payload as a JSON string: `new`, `update`, `end`;
  `<camera>/motion` `ON`/`OFF`). Pictures: `/api/<camera>/latest.jpg`.
- Preset: `frigate` (the hub's `frigate` driver). Sources:
  [Frigate](https://github.com/blakeblackshear/frigate) 0.18.2 and its
  [docs](https://docs.frigate.video) (MIT).

### Blue Iris

Added 2026-10-23 (ADR 0074, 0078): a bridge, the Windows NVR.

- The JSON interface: `POST /json` on the web server (81). `login`
  without a response hands a session (`"reason":"missing response"`);
  then `response` = `MD5("user:session:password")`. `"Invalid session"`
  for one that ended. "Auto-ban IP after attempts" (with an optional
  release); short or empty User-Agents are banned from outside the LAN.
- `camlist`: `optionValue` (the short name), `optionDisplay`,
  `isEnabled`, `isOnline`, `isMotion`, `isTriggered`, `audio`, `ptz`,
  `width`/`height`; groups carry `group` (and `Index`, `@Index`).
  `alertlist` (`camera`, `startdate`): `memo` (the AI's `person:87%`),
  `flags` (AI person 1<<26, vehicle 1<<27, wildlife 1<<31, cancelled
  1<<23), `date`. `ptz` buttons 101–120 go to presets.
- Its RTSP server on the web server's port: `rtsp://<server>:81/<camera>`
  with a Blue Iris user (Digest), H.264 and AAC re-encoded unless
  direct-to-wire. Pictures: `/image/<camera>?session=`.
- Preset: `blue-iris` (the hub's `blueiris` driver). Sources: Blue Iris's
  help (facts only), [ha-blueiris](https://github.com/kramttocs/ha-blueiris)
  (Apache-2.0).

### Flussonic

Added 2026-10-23 (ADR 0074, 0092): a bridge, the media server (Flussonic
Media Server; Flussonic Watcher is its video-surveillance layer).

- The API: `/streamer/api/v3` (older `/flussonic/api/v3`), Basic auth
  with the `edit_auth` (all) or `view_auth` (reads) login of
  `flussonic.conf`. `GET /streams` (`select`, `limit` (100), `cursor`,
  `q`) → `streams[]` (`name`, `title`, `disabled`, `stats.alive`,
  `stats.media_info.tracks[]`: `content`, `codec`, `width`, `height`),
  `next`. `GET /episodes` (`media`, `episode_type` motion, generic, face,
  vehicle; `updated_at_gt` in ms, `poll_timeout` for a long poll, `cursor`)
  → `episodes[]` (`episode_id`, `episode_type`, `media`, `opened_at`,
  `updated_at`, `closed_at`). Event sinks push to an HTTP address (an
  inbound connection): not used. Ports in its examples: HTTP 80, HTTPS
  443, RTSP 554.
- Playback: MSE-LD `ws(s)://<server>/<stream>/mse_ld?tracks=v1a1`: the
  server's first JSON message (`type` `mse_init_segment`, `tracks[]`: `id`,
  `content`, `payload` the init segment in base64), the client's `resume`,
  then one fMP4 fragment (`moof` + `mdat`) per binary message; events
  (`resumed`, `stream_unavailable`) and commands (`pause`, `set_tracks=`)
  as text. Also HLS (`/<stream>/index.m3u8`), RTSP (`rtsp://<server>/<stream>`
  when its port is open), WHEP, `/<stream>/preview.jpg` (thumbnails on).
  Playback authorization is a `token` query checked by the owner's
  `on_play` backend (or securetoken); no Basic auth for playback.
- Watcher's client API (`/watcher/client-api/v3`: `POST /login` with Basic
  for a JWT, `GET /streams` with each stream's `playback_token` and
  `streaming_endpoint`): not built.
- Licences: Flussonic's docs carry no licence (facts only);
  [flussonic/mse-player](https://github.com/flussonic/mse-player) (MIT);
  go2rtc's [pkg/flussonic](https://github.com/AlexxIT/go2rtc/tree/master/pkg/flussonic)
  (MIT).
- Preset: `flussonic` (the hub's `flussonic` driver).

### Milestone XProtect

Added 2026-10-23 (ADR 0074, 0098): a bridge, the video management
system (Essential+, Express+, Professional+, Expert, Corporate; Husky
recorders run it). Everything through its documented API Gateway (the
MIP VMS API, on the management server's IIS since 2022 R1).

- Login: OAuth 2.0 from its identity provider. A basic user by password
  through the gateway: `POST /API/IDP/connect/token` (form:
  `grant_type=password`, `username`, `password`,
  `client_id=GrantValidatorClient`) → `access_token`, `expires_in`
  (Bearer); a wrong one `400 invalid_grant`. A Windows user by IIS's
  Windows authentication (NTLM or Negotiate) at the identity provider
  itself, `POST /IDP/connect/token` (`grant_type=windows_credentials`):
  the gateway doesn't pass NTLM through (Milestone's samples). The
  OpenID configuration at `/API/IDP/.well-known/openid-configuration`
  needs no login.
- Configuration API (`/API/rest/v1`): `GET /cameras` (`?disabled` adds
  the disabled) → `array[]` (`id`, `name`, `displayName`, `enabled`,
  `channel`, `relations.parent` the hardware); `GET /cameras/{id}/streams`
  → `array[].stream[]` (`name`, `streamReferenceId`, `liveDefault`,
  `liveMode`); `GET /hardware/{id}` → `data.model`; `GET /eventTypes`;
  `POST /cameras/{id}?task=JpegGetLive` → `result.jpegDataAsBase64`.
  Errors `{"httpCode", "details": [{"errorText"}]}`.
- Live video: WebRTC with REST signalling (2023 R1; a stream by
  `streamId` and TURN from 2023 R3): `POST /webRTC/session` (`deviceId`
  on 2025 R2 and later, with the related microphone's sound unless
  `includeAudio` is false; `cameraId` before, video only; `streamId`,
  `iceServers`, `playbackTimeNode` for recordings) → `sessionId` and
  `offerSDP` (a JSON `RTCSessionDescription` in a string): the server
  offers. `PATCH /webRTC/session/{id}` with `answerSDP`, and later with
  `token` before the old one runs out. `POST` and `GET
  /webRTC/iceCandidates/{id}` (`candidates[]`, JSON `RTCIceCandidate`s in
  strings; the server's polled). H.264 only. The session ends when its
  UDP does. WebSocket signalling (`/ws/webrtc/v1`, ONVIF's WebRTC
  profile) from 2025 R1, and PTZ over a `commands` data channel: not used.
- Events: the Events and State WebSocket (`/api/ws/events/v1`, 2023 R3):
  the token in the upgrade (or an `authenticate` command first),
  `startSession` (`sessionId` and `eventId` resume within its timeout,
  default 30 s, missed events replayed; `201` new, `200` resumed),
  `addSubscription` (`filters[]`: `modifier`, `resourceTypes`,
  `sourceIds`, `eventTypes`), then `{"events": [...]}` (`type` an event
  type id, `source` `cameras/<id>`, `id`, `time`, `stategroupid` for
  stateful ones). Motion Started and Stopped have fixed ids; analytics
  and devices' events are named by `eventTypes`.
- RTSP: only from the XProtect Open Network Bridge add-on
  (`rtsp://<bridge>:554/live/<camera>[/<stream>]`, its own users): not
  used. The "Media Streaming API" belongs to the App Platform pilot.
- Licences: Milestone's docs (facts); its OpenAPI documents and
  [mipsdk-samples-protocol](https://github.com/milestonesys/mipsdk-samples-protocol)
  are MIT; MS-NLMP (Microsoft's open specification) for NTLMv2.
- Preset: `xprotect` (the hub's `xprotect` driver).

### Roborock

Added 2026-10-23 (ADR 0060, 0094): robot vacuums with a camera (S6 MaxV,
video only; S7 MaxV, S8 MaxV Ultra, Qrevo MaxV, with a microphone), keys
from Roborock's cloud, video on the home network.

- The sign-in (python-roborock's `web_api.py`): `POST
  {us,eu,cn,ru}iot.roborock.com/api/v1/getUrlByEmail?email=` for the
  region, then `sendEmailCode` (`username`, `type=auth`, a
  `header_clientid` of base64 MD5(email + the client's id)) and
  `loginWithCode` (`verifycode`, `verifycodetype=AUTH_EMAIL_CODE`) → the
  token and `rriot` (`u`, `s`, `h`, `k`, `r.a` the API, `r.m` the broker).
  Codes: 2008 no account, 2018 a wrong code, 9002 too many codes, 3006 and
  3009 the user agreement. Newer clients use the v4 calls (`x-mercy-ks`
  signed by `/api/v3/key/sign`, the agreement's version); password
  logins are fading (Home Assistant's integration offers only the code).
  Python-roborock limits the home's data to 5 reads an hour.
- The devices: `getHomeDetail` (the token) → `rrHomeId`; `GET
  {r.a}/user/homes/{id}` with a Hawk header (HMAC-SHA256 with `h` over
  `u:s:nonce:ts:md5(path)::`) → `devices`, `receivedDevices` (`duid`,
  `name`, `localKey`, `productId`, `pv`, `fv`), `products`.
- The broker: MQTT over TLS (8883), user MD5hex(`u:k`)[2:10], password
  MD5hex(`s:k`)[16:], publishing to `rr/m/i/{u}/{user}/{duid}` and reading
  `rr/m/o/…`; "1.0" messages (sequence, random, timestamp, protocol 101 or
  102, AES-128-ECB under MD5(the timestamp's shuffled hex + local key +
  salt), CRC-32) carrying `{"dps":{"101": "{id,method,params}"}}` and back
  in `102`.
- The camera (go2rtc's `pkg/roborock`, python-roborock's
  `CAMERA_PROTOCOL.md`): `get_homesec_connect_status`,
  `check_homesec_password` (MD5 of the pattern's digits, 1 to 9 on its
  grid; wrong ones lock it a while), `start_camera_preview` (`client_id`,
  `quality`, `password`), the app's offer in base64 JSON
  (`send_sdp_to_robot`), the answer polled (`get_device_sdp`, `retry`),
  candidates both ways (`send_ice_to_robot`, `get_device_ice`),
  `get_turn_server` (Roborock's TURN, which the hub never asks),
  `start_voice_chat` (`record`, `play`), `stop_camera_preview`. H.264 and
  Opus; one viewer at a time. Remote driving (`app_rc_*`) and every
  cleaning command exist too: never sent. Reviews say the vacuum announces
  remote viewing. The camera works only after the owner turns on remote
  view (and its pattern) in the Roborock app.
- Licences: go2rtc's `pkg/roborock` (MIT), python-roborock (Apache-2.0);
  humbertogontijo/homeassistant-roborock (GPL-3.0): not used.
- Preset: `roborock` (the hub's `roborock` driver, `signIn` with
  `makerCloud`).

### Yandex

Removed 2026-10-23 (ADR 0100 withdrawn): not
offered; the findings below are kept as research.

Added 2026-10-23 (ADR 0100, which supersedes ADR 0096): Yandex's IP
camera (YNDX-00582, "Дом с Алисой") and the other makers' cameras
Yandex's smart home shows. No RTSP, ONVIF or other local access is
reported; video is through Yandex's cloud only.

- The sign-in (YandexStation's `yandex_session.py`, MIT, at 4e8567b): `GET
  passport.yandex.ru/pwl-yandex` for `__CSRF__`; `POST
  …/pwl-yandex/api/passport/auth/password/submit` (`{"retpath":…}`, the
  `X-CSRF-Token` header) → a track; `POST …/auth/magic/code`
  (`magic_track_id`) → the `link` a QR code holds; the owner scans it in
  the Yandex app; `POST …/auth/magic/code/status` (the track back) until
  `state` is `otp_auth_finished` with a `trackId`; `POST
  …/sessions/get_session` (`track_id`) sets the web session's cookies;
  `POST mobileproxy.passport.yandex.net/1/bundle/oauth/token_by_sessionid`
  with the client id and secret YandexStation names and the cookies in
  `Ya-Client-Cookie` → the `x_token`; `GET …/1/bundle/account/short_info/`
  (`Authorization: OAuth`) → `display_login`. Cookies and a pasted token
  are YandexStation's other two ways.
- The web session again from the token (go2rtc's `pkg/yandex`, MIT, at
  c245815): `POST mobileproxy…/1/bundle/auth/x_token/`
  (`Ya-Consumer-Authorization: OAuth <x_token>`) → `passport_host` and a
  `track_id`; `GET {passport_host}/auth/session/?track_id=` sets the
  cookies (a redirect to `/auth/finish`). Writes carry `csrfToken2` from
  `yandex.ru/quasar` (go2rtc) or `yandex.ru/iot` (YandexStation); a `401`
  is a lapsed session, a `403` a lapsed CSRF token.
- The smart home: `GET iot.quasar.yandex.ru/m/v3/user/devices` →
  `households[].all[]` (`id`, `name`, `type`, `state` online or offline,
  `capabilities`, `properties`, `parameters.snapshot_url`) and an
  `updates_url` WebSocket (`operation` `update_states`, its `message` a
  JSON string of `updated_devices`). Yandex's own camera is
  `devices.types.camera.yandex.mike` with `camera_pan` and `camera_tilt`
  ranges (YandexStation's buttons: relative steps through
  `/m/user/devices/{id}/actions`); other makers' cameras have a
  `devices.capabilities.video_stream` whose `get_stream` action gives an
  HLS `stream_url` (YandexStation's `camera.py`). Pictures:
  `{snapshot_url}/current.jpg` with the session's cookies.
- Live video of Yandex's camera (go2rtc's `internal/yandex/goloom.go`):
  `POST …/m/v3/user/devices/{id}/webrtc/create-room` (`{"protocol":
  "whip"}`, the CSRF header) → `service_url`, `service_name`, `room_id`,
  `participant_id`, `jwt`; a WebSocket to `service_url`: `hello` with the
  room's `credentials`, then `subscriberSdpOffer` (the server offers;
  `subscriberSdpAnswer` back with its `pcSeq`), `webrtcIceCandidate`s,
  every message acknowledged (`ack` with its `uid`), `setSlots` once the
  media connects.
- Licences: YandexStation and go2rtc (MIT): ported with attribution.
  Yandex's official smart home API (`api.iot.yandex.net`) has no stream
  for Yandex's own camera.
- Preset: none (the `yandex` preset and driver were removed, 2026-10-23).

### Ivideon

Added 2026-10-23 (ADR 0101, which supersedes ADR 0095): Ivideon's own
cameras, partner cameras with its firmware and cameras on Ivideon Server.

- Ivideon's API documents aren't public (developers.ivideon.com and
  openapi.ivideon.com are placeholders); its 2016 post on Habr describes
  OAuth 2.0 with the password grant on `openapi-alpha.ivideon.com`, a
  token answer naming `api_host`, scopes such as `live`, and partner kits
  from integration support.
- The sign-in (alexanderznamensky/Ivideon, MIT, v1.3.1): `POST
  openapi-alpha-eu01.ivideon.com/auth/oauth/token?client_id=web-client`,
  form `grant_type=password`, `username`, `password`, `trusted_device`,
  `client_version`, `device_type`, `device_instance_id`; the refresh with
  `grant_type=refresh_token`. The answer: `access_token`,
  `refresh_token`, `expires_in`, `owner_id`, `api_host`. `web-client` is
  Ivideon's web app's client, with no secret.
- The cameras: `POST {api_host}/servers?op=FIND` (`user`, `projection`
  with `cameras`), the bearer token, `Origin` my.ivideon.com. Camera ids
  are `{server}:{camera}`; fields `name`, `online`, `sound_enabled`
  (ivideon-php, GPL-3.0, read for facts only).
- Live video (go2rtc's `pkg/ivideon`, MIT, for public cameras): `GET
  …/cameras/{id}/live_stream?op=GET&access_token=…&q=2&video_codecs=h264
  &format=ws-fmp4` → a WebSocket: JSON `stream-init` (the track's init
  segment in `data`, its `codec_string`), `metadata`, `fragment` (then a
  binary message of fMP4). Pictures: `live_preview?op=GET` (SergGT's
  2mozg-oss, Apache-2.0). With the owner's token rather than `public`:
  not seen in any open-source client.
- Licences: the MIT and Apache-2.0 clients above, ported with
  attribution; ivideon-php (GPL-3.0) for facts only.
- Preset: `ivideon` (the hub's `ivideon` driver, `signIn`).

## Licences

| Project | What it covers | Licence | Camstead |
|---|---|---|---|
| [go2rtc](https://github.com/AlexxIT/go2rtc) | nearly every vendor protocol (`isapi`, `dvrip`, `tapo`, `kasa`, `tutk`, `xiaomi`, `hap`) | MIT | port with attribution |
| [pyHik](https://github.com/mezz64/pyHik), [hikvision-tooling](https://github.com/cameronnewman/hikvision-tooling), [hiktools](https://github.com/MatrixEditor/hiktools) | Hikvision ISAPI events, SADP | MIT | port (SADP facts used, NOTICE) |
| [rroller/dahua](https://github.com/rroller/dahua) | Dahua CGI, DHIP discovery | MIT (not `rpc2.py`, `vto.py`) | port (DHIP facts used, NOTICE) |
| [uiprotect](https://github.com/uilibs/uiprotect), [unifi-protect](https://github.com/hjdhjd/unifi-protect) | UniFi Protect | MIT, ISC | port |
| [Kane610/axis](https://github.com/Kane610/axis) | Axis VAPIX | MIT | port |
| [OpenIPC/python-dvr](https://github.com/OpenIPC/python-dvr) | Xiongmai DVR-IP | MIT | port |
| [pytapo](https://github.com/JurajNyiri/pytapo), [tapo-v4-protocol](https://github.com/freeKC/tapo-v4-protocol) | Tapo | MIT | port |
| [eufy-sdk](https://github.com/mega-yfue/eufy-sdk), [pyEzvizApi](https://github.com/RenierM26/pyEzvizApi), [onvif-parsers](https://github.com/openvideolibs/onvif-parsers), Home Assistant core | eufy, Ezviz, ONVIF events | Apache-2.0 | port |
| [tinytuya](https://github.com/jasonacox/tinytuya), [tuya-local](https://github.com/make-all/tuya-local) | Tuya LAN | MIT | port |
| [YandexStation](https://github.com/AlexxIT/YandexStation) | Yandex's QR sign-in, smart home, cameras | MIT | ported for ADR 0100, removed 2026-10-23 |
| [alexanderznamensky/Ivideon](https://github.com/alexanderznamensky/Ivideon), [2mozg-oss](https://github.com/SergGT/2mozg-oss) | Ivideon's sign-in and camera list; its live preview | MIT; Apache-2.0 | port (ADR 0101) |
| [ivideon-php](https://github.com/Two-Faces/ivideon-php) | Ivideon | GPL-3.0 | facts only, never copy |
| [ha-switchbot-kvs-camera](https://github.com/hsakoh/ha-switchbot-kvs-camera) | SwitchBot's Kinesis cameras | MIT, but built on values taken from SwitchBot's app | not used (ADR 0097) |
| hikvision_next, swann_dvr, tiandy-research | | no licence | facts only |
| Bosch local API docs, Uniview and Dahua API PDFs | | CC BY-NC-ND, copyright | facts only |
| Scrypted's Hikvision and Amcrest plugins | | "Apache" in package.json, no LICENSE file | facts only |
| python-amcrest | Amcrest | GPL-2.0 | never copy |
| node-hikvision-api, libpyvivotek, libpyfoscamcgi, nyxnyx/xmeye, python-kasa, localtuya | | GPL-3.0 | never copy |
| docker-wyze-bridge | Wyze | AGPL-3.0 | never copy |
| ZoneMinder | | GPL-2.0 | never copy |
| XiaoMi/ha_xiaomi_home | | non-commercial | don't touch |

## Still unverified

The checks worth one camera or one page each:

1. **Factory codec defaults** for Dahua, Uniview, Milesight, IDIS, Sunell,
   Tiandy, Vivotek, Pelco, Avigilon, Arecont; Wyze's and eufy's RTSP
   streams; SwitchBot 3K; whether new UniFi Protect versions pick
   "Enhanced" (H.265).
2. **ONVIF behaviour:** whether Hikvision's WS-Discovery answers while
   ONVIF is off (assumed not); whether Imou's Profile-T-only firmware
   serves Media1; Dahua's ONVIF event topics; ONVIF's default on VIGI and
   Hikvision recorders.
3. **Hikvision:** the activation call's password encryption; DVR IP
   channel numbering from 33 (`3301`); the `App-webs/` banner.
4. **Who makes what:** Interlogix TruVision, Annke's non-Hikvision lines,
   Lorex Connect, IC Realtime's 2026 line, which budget brands are
   Longse/TVT builds.
5. **Local-only setup:** whether Ezviz's RTSP switch works without an
   Ezviz login; which Imou models are cloud only; Swann and Night Owl
   lines' current RTSP; Tapo's "Third-Party Compatibility" on 2026
   firmware.
6. **Paths seen only in aggregators:** Pelco, Arecont, Tiandy, ANRAN,
   Yoosee, Arenti, D-Link's `/live2.sdp`, VIGI's third stream, Uniview's
   recorder path, Night Owl's older recorders.
7. **Fingerprints:** `Server:` names for most enterprise brands; OUIs
   for brands without an IEEE block (Annke, Foscam, Zosi, Wansview,
   Vstarcam, Xiongmai).

## Method and sources

- Five passes on the security and prosumer makers (Hikvision family,
  Dahua family, enterprise, prosumer, budget) and one on the consumer
  makers, on 2026-10-18, each reading makers' documents, open-source
  code and the two databases, then merged.
- **ONVIF database** queried through the site's own search backend
  (`/member-tools/?action=product_search`); each product links its
  Declaration of Conformance, FeatureList and InterfaceGuide files.
- **IEEE OUI registry** ([MA-L CSV](https://standards-oui.ieee.org/oui/oui.csv));
  some passes used [Wireshark's manuf file](https://www.wireshark.org/download/automated/data/manuf).
- **CISA KEV** and NVD for the CVEs named above.
- **Licences** read from each repository's LICENSE file or GitHub's
  licence field on 2026-10-18/19.
- Per-preset sources (makers' FAQs, guides, code) are in `catalog.json`.
