# Camstead hub

The hub is the only thing that talks to your cameras. It keeps them on your
home network and sends live video, events and recordings to the Camstead app
on your phone or computer. No account is needed at home.

## Install the add-on

Home Assistant 2026.2 renamed add-ons to **apps**. On an older version, read
"Add-ons" where this says "Apps".

1. In Home Assistant, open **Settings → Apps → Install app**, then **⋮ →
   Repositories**. Add `https://github.com/Lightning-Studio-Soft/camstead` and
   close the dialog.
2. Select **Camstead hub** and click **Install**. The first install downloads
   the repository (about 420 MB) and builds the hub on your Home Assistant
   machine, which can take a long time on a Raspberry Pi.

## First start

1. Start the add-on and open its **Log** tab.
2. While no phone is paired, the log shows a QR code and a
   `camstead://pair?…` link. It works for 10 minutes; restart the add-on
   for a new one.
3. In the Camstead app, tap **I have a hub** and scan the code (or **Paste
   link**). The first phone or computer becomes the owner.
4. Tap **Add camera**. Pick one the hub found, or type its address. What works,
   and what each brand needs first:
   [cameras](https://github.com/Lightning-Studio-Soft/camstead/blob/main/docs/cameras.md).

Something doesn't connect?
[Help is here](https://github.com/Lightning-Studio-Soft/camstead/blob/main/hub/README.md#it-doesnt-connect).

## Network

The add-on uses the host network:

| Port | Use |
|---|---|
| 8443/tcp | The app's API (HTTPS; the app pins the hub's certificate at pairing) |
| 8555/udp | Live video (WebRTC) |

Devices on your Wi-Fi must be able to reach both. Cameras never need to be
reachable from outside your home, and you never need to forward router ports.

## Options

| Option | Use |
|---|---|
| `cloud_url` | Optional. Forces the helper (rendezvous and push relay) instead of the choice in the app: one you run yourself (`cloud/selfhost`). Leave empty and choose in the app: after pairing, "Away from home" offers Camstead cloud (recommended), Home only or your own helper; Settings → Hub changes it later. |
| `advertise` | Optional. Addresses phones can try away from home, comma separated, for example your Tailscale IP or MagicDNS name (`100.101.102.103, hub.tail1234.ts.net`). Needed with the Tailscale add-on, whose address the hub can't see on its own. |
| `turn_url` | Optional. Your TURN server (`host:3478`), for phones whose network blocks direct video. |
| `turn_secret` | The TURN server's `static-auth-secret`. Required with `turn_url`. |
| `drivers` | Optional. External camera drivers for other brands, comma separated paths such as `/config/acme-driver`. Copy each one into the add-on's config folder (`addon_configs/…camstead_hub` over Samba or SSH; `/config` inside the add-on). The image has no shell or Python, so a driver must be a single executable (a Rust or Go program). |
| `mqtt_url` | Optional. Your MQTT broker, for Home Assistant: `mqtt://user@core-mosquitto:1883` with the Mosquitto add-on (`mqtts://` for TLS). Empty: off. |
| `mqtt_password` | The broker user's password. |
| `mqtt_prefix` | Optional. Topic prefix, `camstead` when empty. Give each hub its own on a shared broker. |
| `mqtt_discovery_prefix` | Optional. Home Assistant's discovery prefix, `homeassistant` when empty. |

## Home Assistant

With `mqtt_url` set, your cameras appear in Home Assistant by themselves
(MQTT discovery), one device each:

- **Sensors** for what each camera detects (motion, person, vehicle, pet,
  visitor, crying), and its **last event's picture**.
- **Switches** for privacy mode and the siren, and a **light** for a
  floodlight, where the camera has them.
- **Camstead Home Mode**, to switch Home and Away from automations.

Create a user for the hub in the Mosquitto add-on (or Home Assistant's
People → Users) and use it here.

**Anyone who can publish on your broker can control your cameras**:
switch Away off, turn privacy mode off, or sound a siren. Keep the broker
behind a password, and don't share its users. Changes from Home Assistant
show in the app's activity log as "Home Assistant (MQTT)". Topics and
payloads: `contracts/mqtt.md` in the source.

## Away from home without a cloud

- **With a VPN (Tailscale, WireGuard):** put the hub's VPN address in
  `advertise` (Tailscale and WireGuard interfaces on the host are found on
  their own). The app tries it when the home network doesn't answer.
- **With your own helper:** run `cloud/selfhost` on a small server and set
  `cloud_url` (and `turn_url`/`turn_secret` if you run its TURN server).
- **Alerts without Google (Android):** install a UnifiedPush app such as ntfy on the
  phone; the hub sends alerts to it directly, with or without a helper.

## Data

Everything the hub keeps (its identity, paired phones, cameras, events and
clips) is in the add-on's `/data`, so Home Assistant backups include it.
Camera passwords go nowhere else, unless you turn on hub backup (Camstead
Plus): then our cloud keeps an encrypted copy we can't open.

## Limits (experimental)

- The image builds from source on your Home Assistant machine, at the first
  install and at each update.
- Live video is passed through as the camera sends it (H.264 and H.265); the
  hub doesn't transcode video.
