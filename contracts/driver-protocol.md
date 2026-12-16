# Driver protocol (version 1)

How the hub talks to an **external camera driver**: a separate program, in
any language, that supports one camera brand (ADR 0021). The hub starts it
with `--driver <executable>` and keeps it running.

Examples of every message are in [`fixtures/driver/`](fixtures/driver/),
checked from Rust (`camstead-driver-sdk/tests/fixtures.rs`) and Python
(`hub/drivers/sample-python/test_driver.py`). The guide is
[`docs/drivers.md`](../docs/drivers.md).

## Transport

- The hub starts the driver as a child process, with no arguments, in its
  own process group, with the hub's environment.
- **JSON-RPC 2.0, one JSON object per line** (UTF-8, `\n`), in both
  directions: the hub writes to the driver's **stdin**, the driver writes to
  its **stdout**. A line is at most 16 MiB.
- **Stdout is the protocol's only.** Anything else there is an error. The
  driver logs to **stderr**; the hub copies each line to its own log, with
  camera passwords replaced by `<redacted>`.
- The hub sends requests (`id`: an integer) and may send several before the
  first is answered. Answer each with the same `id`, in any order. A driver
  that answers one at a time works, but a slow camera then holds up the
  others.
- The driver sends **notifications** (no `id`). It sends no requests in
  version 1 (the hub answers them with `-32601`).
- **Stdin closing means exit.** The hub closes it after `shutdown`, and it
  closes by itself if the hub dies.

## Errors

A failed request is a JSON-RPC error. Driver errors use code `-32000` and
say what went wrong in `data.kind`:

| `kind` | Meaning | The hub's view |
|---|---|---|
| `auth_failed` | The camera refused the username or password | `camera_auth_failed`; status `auth_failed` |
| `offline` | The camera didn't answer | `camera_offline` |
| `unsupported` | The camera or the driver can't do this | `unsupported` |
| `invalid_setting` | An option the driver can't use (a bad URL) | `invalid_request` |
| `unknown_camera` | No camera with this handle | The hub restores the camera, then retries later |
| `other` (or none) | Anything else | `camera_offline` |

```json
{"jsonrpc":"2.0","id":4,"error":{"code":-32000,"message":"the camera refused the password","data":{"kind":"auth_failed"}}}
```

Standard codes: `-32700` (a line that isn't JSON; `id` null), `-32600`,
`-32601` (method not found: the hub treats it as `unsupported`), `-32602`
(invalid params), `-32603`. The `message` may be shown in the app: keep it
short, and never put a password in it.

## Lifecycle

1. **`initialize`** first. The hub checks the version and the brand.
2. `discover` and `probe` when the user looks for cameras.
3. `connect` when the user adds one. The hub picks the camera's **handle**
   (`camera`), and every later call names it.
4. `restore` for each camera added earlier, when the hub or the driver
   starts. Same handles after a driver restart.
5. `streamSource` after `connect` and after each `restore`.
6. `subscribe` for events; `snapshot`, `ptz`, `siren`, `privacy`… as people
   use the app.
7. `close` when a camera is removed; `shutdown` when the hub stops.

**Restarts.** If the driver exits or stops answering (three calls in a row
time out and it has said nothing for a minute), the hub starts it again
after 1, 2, 5, 10, then 30 s (back to 1 s once it ran a minute). It sends
`initialize` and restores every camera. Meanwhile calls fail as `offline`,
event streams end, and the cameras show reconnecting (offline after 15 s
unless their video still plays: the hub pulls RTSP itself). A driver that
names another brand after a restart isn't used.

## Methods (hub → driver)

Timeouts are the hub's; a late answer counts as `offline`.

| Method | Params | Result | Timeout |
|---|---|---|---|
| `initialize` | `{protocol, hub}` | `{protocol, brand, name, discoveryPort?, version?}` | 10 s |
| `discover` | `{}` | `{devices: [{host, name?, model?}]}` | 4 s |
| `probe` | `{host}` | `{match}` | 3 s |
| `connect` | `{camera, host, username, password, options}` | camera info (below) | 30 s |
| `restore` | `{camera, host, username, password, extra}` | `{}` | 15 s |
| `streamSource` | `{camera, stream}` | `{url, username?, password?}` | 10 s |
| `snapshot` | `{camera, stream}` | `{jpeg}` (base64) | 10 s |
| `ptz` | `{camera, request}` | `{}` | 3 s |
| `siren` | `{camera, on, durationSeconds?}` | `{}` | 10 s |
| `privacy` | `{camera}` | `{on}` | 10 s |
| `setPrivacy` | `{camera, on}` | `{on}` (the state read back) | 10 s |
| `light` | `{camera}` | `{on, brightness?}` | 10 s |
| `setLight` | `{camera, on, brightness?}` | `{on, brightness?}` | 10 s |
| `subscribe` | `{camera}` | `{}` | 15 s |
| `close` | `{camera}` | `{}` | 5 s |
| `shutdown` | `{}` | `{}` | 5 s |

Only `initialize`, `connect`, `restore`, `streamSource`, `close` and
`shutdown` are required. Answer `unsupported` (or `-32601`) for the rest;
the camera's capabilities should agree.

### `initialize`

The hub sends `{"protocol": 1, "hub": "camstead-hub 0.1.0"}`. Answer with
the version you speak (`1`); the hub refuses any other.

- `brand`: stored with each camera. 2–32 characters: lowercase letters,
  digits, `-` and `_`, starting with a letter. Not a built-in brand
  (`reolink`, `rtsp`, `onvif`) or another driver's.
- `name`: shown to people ("Acme cameras").
- `discoveryPort`: a TCP port only this brand's cameras open. The hub scans
  the home network for it in `GET /v1/discovery`.
- `version`: yours, for logs.

### `discover` and `probe`

- `discover` returns the cameras the driver finds by itself (its own
  broadcast, a cloud-free API). The first driver to claim a host names its
  brand in discovery (built-in drivers come first).
- `probe` answers whether `host` is this brand's camera: quick, no
  credentials. The hub asks each driver in turn when an address is added
  without a brand.

### `connect`

`options` is what the user typed besides the address: `{"mainUrl", "subUrl"}`
today (strings or null). Check the credentials (`auth_failed`) and answer
the camera's details:

```json
{"name": "Porch", "model": "A-100", "firmware": "2.4.1", "serial": "A100-0001",
 "capabilities": {"ptz": {"pan": true, "tilt": true, "zoom": false, "presets": true},
                  "siren": true, "light": true, "snapshot": true, "privacy": true,
                  "detections": ["motion", "person", "vehicle"]},
 "streams": [{"id": "main", "codec": "h264", "width": 2560, "height": 1440, "fps": 20, "bitrateKbps": 4096},
             {"id": "sub", "codec": "h264", "width": 640, "height": 360, "fps": 10, "bitrateKbps": 512}],
 "extra": {"channel": 0}}
```

- `capabilities` and `streams` have the shapes of `hub-api.md` (`Camera`).
  Missing capability fields are false; detection kinds the hub doesn't know
  are dropped (`motion`, `person`, `vehicle`, `pet`, `visitor`, `cry`).
- Version 1 has no talk, SD card, alert webhooks or camera settings: the hub
  turns `talk`, `sdCard` and `alertWebhook` off. `audio` is found in the
  stream. Nor camera administration or network settings (2026-10-17): the
  hub clears `admin`.
- At least one stream; `sub` is the one kept open (live view starts at
  once, events record from it). A camera with one stream calls it `sub`.
- `extra` is anything you need to restore the camera later. The hub keeps
  it as plain JSON: **never a password** (`restore` brings those).
- `serial` (optional) identifies the camera for its claim (`homes.md` §3):
  the hub sends Camstead cloud only a salted hash of your brand and it, so
  give the camera's own serial or UID, the same on every hub. Without one,
  the camera can't be claimed.
- `factoryLogin` (optional, `true` only): the camera took its factory login
  (its default user with an empty password, as after a factory reset).
  It's the hub's proof of a reset when someone takes over a camera another
  home claims, so say it only when the login given was exactly that
  (`fixtures/driver/connect_response_factory.json`); the hub also ignores
  it unless the password it gave was empty.
- The Rust and Python samples report the serial `SAMPLE-<host>` (or
  `options.serial`), and with `SAMPLE_FACTORY=1` take an empty password as
  their factory login.

### `restore`

The camera was added before; the hub or the driver just started. Rebuild it
from `extra` and answer at once, **without contacting the camera**: later
calls report it `offline` if it is. If `restore` fails, the hub tries again
(after 2, 4, 10, 20, then 60 s).

### `streamSource`

Where the hub pulls the stream (`stream`: `main` or `sub`). The hub's media
engine does RTSP itself (H.264 or H.265, ADR 0049), so drivers never touch video.

- `url`: `rtsp://` or `rtsps://`, **without credentials**.
- `username` and `password`: absent or empty means the camera's own.

The hub keeps the URL with the camera (not the password), so the stream
starts at once after a hub restart. It asks again after each `restore` and
uses a changed answer when the camera's events reconnect.

### `snapshot`

A JPEG of the current frame, base64 (standard, padded). `sub` asks for a
small one (thumbnails, alert pictures).

### `ptz`

`request` is the hub's `PtzRequest`: `{"action":"move","direction":"left","speed":5}`
(directions `left`, `right`, `up`, `down`, `leftUp`, `leftDown`, `rightUp`,
`rightDown`), `{"action":"stop"}` or `{"action":"preset","preset":1}`
(never the hub API's `{"action":"guard"}`: protocol 1 has no guard
position, preset list, patrol, tracking or calibration, and the hub
clears those capabilities). The
hub sends a stop when nobody renews a move for 2 s, retries a failed stop,
and sends one command at a time per camera. Answer quickly: a stop must
land.

### `subscribe`

Start sending `event` notifications for the camera, then answer. A new
`subscribe` replaces the old one. If the camera's event channel drops, send
`eventsEnded`; the hub subscribes again (after 1, 2, 5, then 10 s). The
camera's status is `online` while it's subscribed or its video plays.

## Notifications (driver → hub)

| Method | Params | Meaning |
|---|---|---|
| `event` | `{camera, detections: [...]}` | **Every** detection active now; `[]` is all clear. The hub turns changes into events (start, end), snapshots, clips and alerts. |
| `privacy` | `{camera, on}` | Privacy mode switched, also from another app. |
| `eventsEnded` | `{camera, reason?}` | The camera's events stopped; the hub subscribes again. |

```json
{"jsonrpc":"2.0","method":"event","params":{"camera":"019a0b1c-…","detections":["motion","person"]}}
```

Notifications may come before the answer to `subscribe`.

## Security

- The hub gives the driver the camera's password in `connect` and `restore`
  only. Don't log it, don't put it in `extra`, error messages or stream
  URLs. The hub redacts the passwords it knows from the driver's log and
  error messages anyway.
- Cameras stay on the home network (AGENTS.md rule 2): a driver talks to
  cameras on the LAN, never to a vendor's cloud relay.
- The driver runs with the hub's permissions. Install only drivers you
  trust.

## Versions

`protocol` is `1`. A later version adds methods or fields; drivers answer
`-32601` for methods they don't know, and both sides ignore fields they
don't know.
