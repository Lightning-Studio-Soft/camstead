# MQTT and Home Assistant (2026-10-12)

ADR 0022, `contracts/mqtt.md`. The hub publishes its cameras to an MQTT
broker with Home Assistant discovery and takes commands back.

**Captured:** two scripts on this machine (Linux, the `.#rust` dev shell),
with a debug build of this tree. No real camera: the hub console's demo
cameras (`hub/crates/camstead-hub/examples/dev_demo.rs`; Living Room,
Front Door, Backyard, and Garage, which is unreachable). Their sirens do
nothing. Event pictures are an ffmpeg `testsrc2` frame, so no real home is
shown. Text results only; the full logs stay in `private/` (gitignored).

| Script | What | Result |
|---|---|---|
| `mqtt_qa.sh` | mosquitto 2.1.2 with a password; `mosquitto_sub` records every topic, `mosquitto_pub` plays Home Assistant | 32 passed, 0 failed |
| `ha_qa.sh` | A fresh Home Assistant 2026.9.4 (nixpkgs, `home-assistant.nix`), onboarded and given the MQTT integration through its API, on the same kind of broker | 30 passed, 0 failed |

```bash
nix develop .#rust -c docs/qa/2026-10-12-mqtt/mqtt_qa.sh docs/qa/2026-10-12-mqtt/private/run
nix develop .#rust -c docs/qa/2026-10-12-mqtt/ha_qa.sh docs/qa/2026-10-12-mqtt/private/ha
```

The automated tests cover the same ground against rumqttd inside the test
process (`cargo test -p camstead-hub --test api mqtt`, part of `make check`).

## 1. mosquitto (`mqtt_qa.sh`)

| # | Check | Result |
|---|---|---|
| 1 | The hub comes online (`camstead/status online`) | PASS |
| 2 | 22 discovery configs: the mode, and 6 + 4 + 8 + 3 for the cameras | PASS |
| 3 | Backyard's floodlight config has brightness (its first read had one) | PASS |
| 4 | Garage (unreachable) `offline`, Living Room `online` | PASS |
| 5 | Backyard starts in privacy mode (`ON`); its light `{"brightness":80,"state":"OFF"}` | PASS |
| 6 | A person in Living Room: `person ON`, its picture (17,145 bytes), `OFF` after 6 s | PASS |
| 7 | `camstead/mode/set away`: `camstead/mode away`, the hub is in Away, its log says `by="Home Assistant (MQTT)"` | PASS |
| 8 | Backyard `privacy/set OFF`, `light/set {"state":"ON","brightness":30}`: both read back | PASS |
| 9 | Living Room `siren/set ON`: `ON`, then `OFF` 10 s later | PASS |
| 10 | `mode/set vacation` and a siren for Front Door (no siren): ignored and logged | PASS |
| 11 | A retained `mode/set home` is forwarded live (MQTT's rule) and obeyed; after a broker restart that kept it, it comes back on subscription and is ignored; the hub stays Away | PASS |
| 12 | A broker that lost everything: the hub reconnects and publishes the same 45 retained topics as at start | PASS |
| 13 | Home Assistant's birth message (`homeassistant/status online`): everything published again | PASS |
| 14 | `remove Garage`: empty retained payloads on its configs and states; nothing of Garage left; 19 configs left | PASS |
| 15 | `kill -9` the hub: the broker publishes its last will, `camstead/status offline` | PASS |
| 16 | The broker password (random per run) is in no log | PASS |

What `mosquitto_sub` saw (time, retain flag, topic, payload; ids shortened):

```
12:54:03 0 camstead/camera/…ca06/availability online           ← Living Room
12:54:03 0 camstead/camera/…0c12/privacy ON                    ← Backyard
12:54:03 0 camstead/camera/…0c12/light {"brightness":80,"state":"OFF"}
12:54:03 0 camstead/camera/…3685/availability offline          ← Garage
12:54:03 0 camstead/status online
12:54:06 0 camstead/camera/…ca06/person ON
12:54:12 0 camstead/camera/…ca06/person OFF
12:54:13 0 camstead/mode/set away
12:54:13 0 camstead/mode away
12:54:13 0 camstead/camera/…0c12/light/set {"state":"ON","brightness":30}
12:54:13 0 camstead/camera/…0c12/light {"brightness":30,"state":"ON"}
12:54:13 0 camstead/camera/…ca06/siren ON
12:54:23 0 camstead/camera/…ca06/siren OFF
12:54:23 0 camstead/status offline                             ← broker stopping
12:54:24 0 camstead/status online                              ← back, everything again
12:54:31 0 homeassistant/status online
12:54:31 0 homeassistant/image/camstead_<hub>/…3685_snapshot/config        ← Garage removed:
12:54:31 0 camstead/camera/…3685/availability                     empty payloads
12:54:34 0 camstead/status offline                             ← hub killed: its last will
```

The hub's log for the same run:

```
INFO camstead_mqtt::bridge: mqtt bridge on; anyone who can publish on this broker can change Home/Away, privacy mode, floodlights and sirens broker=mqtt://127.0.0.1:18830 prefix=camstead discovery=homeassistant
INFO camstead_mqtt::bridge: mqtt connected broker=mqtt://127.0.0.1:18830
INFO camstead_hub::mqtt: mode changed mode=Away by="Home Assistant (MQTT)"
WARN camstead_mqtt::bridge: mqtt: command ignored: the mode is home or away topic="camstead/mode/set"
WARN camstead_mqtt::bridge: mqtt: this camera can't do that camera="…ca6e"
WARN camstead_mqtt::bridge: mqtt: Mqtt state: Connection closed by peer abruptly; retrying in the background broker=mqtt://127.0.0.1:18830 failures=1
INFO camstead_mqtt::bridge: mqtt broker reachable again broker=mqtt://127.0.0.1:18830 failures=1
WARN camstead_mqtt::bridge: mqtt: ignoring a retained command; clear it on the broker topic="camstead/mode/set"
INFO camstead_mqtt::bridge: mqtt: Home Assistant started; publishing everything again
```

## 2. Home Assistant 2026.9.4 (`ha_qa.sh`)

Home Assistant made 22 entities of the discovery configs (state after the
hub came up):

```
binary_sensor.backyard_motion        off          Backyard Motion
binary_sensor.backyard_person        off          Backyard Person
binary_sensor.backyard_pet           off          Backyard Pet
binary_sensor.backyard_vehicle       off          Backyard Vehicle
binary_sensor.front_door_motion      off          Front Door Motion
binary_sensor.front_door_person      off          Front Door Person
binary_sensor.front_door_visitor     off          Front Door Visitor
binary_sensor.garage_motion          unavailable  Garage Motion
binary_sensor.garage_person          unavailable  Garage Person
binary_sensor.living_room_motion     off          Living Room Motion
binary_sensor.living_room_person     off          Living Room Person
binary_sensor.living_room_pet        off          Living Room Pet
image.backyard_last_event            unknown      Backyard Last event
image.front_door_last_event          unknown      Front Door Last event
image.garage_last_event              unavailable  Garage Last event
image.living_room_last_event         unknown      Living Room Last event
light.backyard_floodlight            off          Backyard Floodlight
select.camstead_home_mode            home         Camstead Home Mode
switch.backyard_privacy_mode         on           Backyard Privacy mode
switch.backyard_siren                off          Backyard Siren
switch.living_room_privacy_mode      off          Living Room Privacy mode
switch.living_room_siren             off          Living Room Siren
```

Devices (Home Assistant's device registry, through its template API):

```
Camstead Home | Camstead | Camstead hub | 0.1.0       | via False
Backyard      | Demo     | RLC-811A     | v3.1.0.2368 | via True
Living Room   | Demo     | E1 Pro       | v3.1.0.4417 | via True
```

| # | Check | Result |
|---|---|---|
| 1 | The MQTT integration is set up on mosquitto (config flow over the API) | PASS |
| 2 | 22 entities, states as above; the floodlight's `supported_color_modes` `["brightness"]` | PASS |
| 3 | Backyard and the hub are devices with maker, model and firmware; the cameras sit under the hub | PASS |
| 4 | A person in Living Room: `binary_sensor` on, then off; `image.living_room_last_event` serves the 17,145-byte picture (`/api/image_proxy`) | PASS |
| 5 | `select.select_option` away: the hub is in Away | PASS |
| 6 | `switch.turn_off` Backyard privacy mode: off | PASS |
| 7 | `light.turn_on` at 50 %: Home Assistant sent `{"state":"ON","brightness":50}` and shows 128/255 | PASS |
| 8 | `switch.turn_on` Living Room siren: on, then off after 10 s | PASS |
| 9 | `remove Garage`: its entities are gone from Home Assistant | PASS |
| 10 | `kill -9` the hub: every entity unavailable (the last will) | PASS |
| 11 | No MQTT or discovery warning in Home Assistant's log; the broker password in no hub log | PASS |

## Not covered

- A real camera: the demo driver stands in. Commands go through the same
  `CameraManager` calls as the API, which the hub's tests and earlier QA
  cover against the E1 Pro (privacy, snapshots). The E1 Pro has no
  floodlight; its siren was not sounded.
- `mqtts://` against a broker with a public certificate (TLS setup is
  unit-tested; no such broker here).
- The Home Assistant add-on with Supervisor (the options are read by
  `addon::options`, unit-tested).
