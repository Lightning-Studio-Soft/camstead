# MQTT and Home Assistant

ADR 0022. With `--mqtt-url` (the add-on's `mqtt_url`), the hub keeps its
cameras, their live detections, event pictures and the Home/Away mode on
the owner's MQTT broker, announced with Home Assistant's MQTT discovery.
It takes commands back: the mode, privacy mode, floodlights and sirens.
Off when no URL is set.

```
camera ──LAN──▶ hub ──MQTT 3.1.1 (mqtt:// or mqtts://)──▶ broker ◀──▶ Home Assistant
```

The bridge is `hub/crates/camstead-mqtt`; `camstead-hub/src/mqtt.rs`
wires it in. The examples below use the defaults: prefix `camstead`,
discovery prefix `homeassistant`. `<hub>` and `<camera>` are the hub's and
the camera's ids (UUIDs, as in `hub-api.md`); names only ever appear in
payloads.

> **Anyone who can publish on the broker controls the hub.** The broker has
> no Camstead roles: any client allowed to publish to `camstead/#` can set
> Away or Home, turn privacy mode off, switch floodlights and **sound a
> camera's siren**. Give the broker passwords and ACLs (Home Assistant's
> Mosquitto add-on requires a login), and use a different `--mqtt-prefix`
> per hub on a shared broker.

## Connection

| | |
|---|---|
| URL | `mqtt://[user[:password]@]host[:port]` (1883), `mqtts://…` (8883). Percent-encode `@`, `:` and `/` in the user or password. No path or query. |
| Password | In the URL, or `--mqtt-password` / `CAMSTEAD_MQTT_PASSWORD` / the add-on's `mqtt_password` (wins). Never logged; errors never repeat the URL. |
| TLS | The system's root certificates (Mozilla's when the system has none). No client certificates. |
| Client id | `camstead-` and the last 12 hex digits of the hub id (21 characters). |
| Session | Clean session, keep-alive 30 s, QoS 1 for everything. |
| Last will | `camstead/status` = `offline`, retained. |
| Reconnects | After 1 s, doubling to 60 s, for as long as the hub runs. A broker that's down never holds the hub up. |
| Packets | Up to 8 MiB out (pictures), 256 KiB in. A larger picture is skipped and logged. |

On every connection the bridge subscribes to `camstead/mode/set`,
`camstead/camera/+/+/set`, `homeassistant/status` and
`homeassistant/+/camstead_<hub>/+/config`, then publishes everything below
(a restarted broker may have lost it all), `camstead/status` = `online`
last. When Home Assistant says `online` on `homeassistant/status`, it
publishes everything again. When the hub stops it publishes `offline` and
disconnects.

## What the hub publishes

Every message the hub publishes is **retained**, QoS 1, except automations'
runs (below). Exactly what it
publishes for `fixtures/mqtt/input.json` (a hub in Away mode and a camera
that can do everything) is `fixtures/mqtt/published.json`, in order.

| Topic | Payload | When |
|---|---|---|
| `camstead/status` | `online` \| `offline` | The hub's availability; `offline` is its last will. |
| `camstead/mode` | `home` \| `away` | On every change, whoever made it. |
| `camstead/camera/<camera>/availability` | `online` \| `offline` | `online` while the camera's status is `online` or `privacy`. |
| `camstead/camera/<camera>/<kind>` | `ON` \| `OFF` | Each kind in `capabilities.detections`, from the camera's live `activity`. |
| `camstead/camera/<camera>/privacy` | `ON` \| `OFF` | With `capabilities.privacy`, once known; kept while the camera is unreachable. |
| `camstead/camera/<camera>/light` | `{"state":"ON","brightness":80}` | With `capabilities.light`: read back after each command, when the camera is first seen and every 2 minutes (changes from the app arrive no other way). `brightness` 0–100, absent when the camera doesn't say. |
| `camstead/camera/<camera>/siren` | `ON` \| `OFF` | With `capabilities.siren`: `ON` after an MQTT command, back to `OFF` after its 10 s. A siren started from the app doesn't show. |
| `camstead/camera/<camera>/snapshot` | JPEG bytes | With `capabilities.snapshot`: an event's picture, once saved (one per burst). |

Kinds: `motion`, `person`, `vehicle`, `pet`, `visitor`, `cry`.

### Automations' runs (ADR 0038)

| Topic | Payload | When |
|---|---|---|
| `camstead/automation/<automation>` | The run as JSON (`hub-api.md` → Automations → `Payload`; `fixtures/automations/payload.json`) | An automation with an `mqtt` step ran. **Not retained**: it's something that happened, not a state. |

`<automation>` is the rule's id. Lost while the broker is away (the rule's
run still says `ok`: the message was queued). A Home Assistant automation
can listen on the topic (an MQTT trigger), or pick the rule from the hub's
device (a device trigger, below).

<!-- automations v2 (2026-10-17, ADR 0042) -->
Each rule with an `mqtt` step is also a **device trigger** on the hub's
device in Home Assistant (discovery `device_automation`, below): "When
*Person at night* ran" in its automation editor, with the run's JSON as
the trigger's payload (`trigger.payload_json`). A rule renamed updates it;
one deleted, or left without an `mqtt` step, clears it.

## Home Assistant discovery

Topic: `homeassistant/<component>/camstead_<hub>/<object>/config`, retained.
Every config has `unique_id`, `device` and `origin` (`Camstead`, the hub's
version, `https://mycamstead.com`), except device triggers, which take
neither `unique_id` nor `origin`.

| Component | Object | Name | Topics | Details |
|---|---|---|---|---|
| `select` | `mode` | Mode | `camstead/mode`, commands on `camstead/mode/set` | Options `home`, `away`. Availability: the hub. |
| `binary_sensor` | `<camera>_<kind>` | Motion, Person, Vehicle, Pet, Visitor, Crying, Loud sound | `camstead/camera/<camera>/<kind>` | Device class `motion` (motion, person, vehicle, pet), `occupancy` (visitor), `sound` (cry, sound: the hub's own, ADR 0117). |
| `image` | `<camera>_snapshot` | Last event | `image_topic` `…/snapshot` | `image/jpeg`. |
| `switch` | `<camera>_privacy` | Privacy mode | `…/privacy`, commands on `…/privacy/set` | |
| `light` | `<camera>_light` | Floodlight | `…/light`, commands on `…/light/set` | JSON schema. `supported_color_modes` `["brightness"]` with `brightness_scale` 100 once a read-back has a brightness, else `["onoff"]`. |
| `switch` | `<camera>_siren` | Siren | `…/siren`, commands on `…/siren/set` | Only with `capabilities.siren`. |
| `device_automation` | `automation_<automation>` | (the rule's name, as `subtype`) | `topic` `camstead/automation/<automation>` | ADR 0042: `automation_type` `trigger`, `type` `ran`, on the hub's device; one per rule with an `mqtt` step (`fixtures/mqtt/published.json`, from `input.json`'s `automations`). No `unique_id`, availability or `origin`. |

Devices: the hub is `camstead_<hub>` ("Camstead <hub name>", maker Camstead,
model "Camstead hub"). Each camera is `camstead_<camera>` with its name,
model, firmware as `sw_version`, the maker from its brand (`reolink` →
Reolink; none for `rtsp` and `onvif`, which name a protocol) and
`via_device` the hub. The camera's address and serial number are never
published.

Camera entities are available while both `camstead/status` and the
camera's `availability` say `online` (`availability_mode` `all`).

## Commands (Home Assistant → hub)

Never retained: a retained command would run again on every reconnect, so
the bridge ignores one that arrives with the retain flag and logs it.
`fixtures/mqtt/commands.json` lists payloads and what they mean.

| Topic | Payload | Does |
|---|---|---|
| `camstead/mode/set` | `home` \| `away` (any case) | `PUT /v1/mode`; ignored when already so. |
| `camstead/camera/<camera>/privacy/set` | `ON` \| `OFF` | `PUT /v1/cameras/{id}/privacy`. The new state comes from the camera. |
| `camstead/camera/<camera>/light/set` | `{"state":"ON","brightness":60}`, `{"state":"OFF"}`, `ON`, `OFF` | `PUT /v1/cameras/{id}/light`; brightness 0–100 (rounded, clamped), kept when absent. |
| `camstead/camera/<camera>/siren/set` | `ON` \| `OFF` | `POST /v1/cameras/{id}/siren`: on for 10 s, or off. |

Commands go through the same calls as the API and the same checks on the
camera (`unsupported`, `privacy`, `camera_offline`); a failure is logged
and changes no state topic. Each is recorded in the activity log
(`GET /v1/audit`) with actor `Home Assistant (MQTT)` and no device, and the
mode's `changedBy` says the same. Anything else on these topics (an unknown
camera, a kind it can't do, a bad payload) is logged and ignored.

## Removed cameras and stale configs

- A camera removed while the bridge is connected: every topic it had
  (`fixtures/mqtt/removed.json`) gets an empty retained payload, which
  removes the entities from Home Assistant and the messages from the broker.
- A capability that goes away clears its config and state the same way.
- Configs under `camstead_<hub>` that the broker kept from before (a camera
  removed while the hub was away from the broker) come back on
  subscription. The bridge clears any it no longer has, with every topic of
  a camera the hub no longer has.
