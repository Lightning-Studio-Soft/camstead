<p align="center">
  <img src="app/assets/icon/icon.png" width="96" height="96" alt="Camstead icon" />
</p>

<h1 align="center">Camstead</h1>

<p align="center">
  <strong>Watch and control your own security cameras from your phone, through a small hub in your home.</strong>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#guides">Guides</a> ·
  <a href="docs/cameras.md">Cameras</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="https://mycamstead.com">Website</a>
</p>

<p align="center">
  <img src="docs/media/demo.gif" width="400" alt="Camstead in demo mode: the cameras, a live view, an event's clip, then Away" />
  <br />
  <sub>Demo mode, with illustrated cameras.</sub>
</p>

> **Where to get it.** The app for Mac, Windows and Linux:
> [mycamstead.com/download](https://mycamstead.com/download). The hub:
> [mycamstead.com/hub](https://mycamstead.com/hub). Every version, with an
> Android APK you can install yourself:
> [Releases](https://github.com/Lightning-Studio-Soft/camstead/releases).
> The iPhone and Android apps are still in testing and aren't in the App Store
> or on Google Play yet.

## Why Camstead

- **Your cameras, your home.** A hub at home is the only thing that talks to
  your cameras. At home, video stays on your network. (A few brands only work
  through their maker's cloud; you choose that per camera.)
- **No subscription for the core.** Live view, alerts, Home and Away, and
  recordings to your own storage are free.
- **Local first.** At home, everything works with no account and no
  internet.
- **Open source.** All of it: the app, the hub and the cloud helpers.

## What works today

- **Live view** in Standard or HD, with sound, pan and tilt, two-way talk,
  snapshots and the siren.
- **Events** for motion, people, vehicles, pets and doorbell rings, each
  with a clip.
- **Alerts per camera**, one choice for Home and another for Away: the
  doorbell always, the living room only when you're out. Snooze a camera from
  the app or from the alert itself.
- **Home and Away**: by hand, on a schedule, or when everyone has left.
- **Recording** of events or 24/7, to the hub's disk, a NAS folder or your
  own S3 bucket.
- **Sharing**: invite family to some or all cameras; give guests access for
  a while.
- **Away from home**: an encrypted connection to your hub. Nothing to open
  on your router.
- **Optional AI on the hub** that spots people, vehicles and pets. Off until
  you turn it on.
- **Apps** for iPhone (with layouts for the iPhone Duo), Android, Mac,
  Windows and Linux.

Hardware checked so far: a Reolink E1 Pro, a Reolink Video Doorbell and a
TP-Link Tapo C100. Other brands are built from public documentation and
tested against fakes. Details in [`docs/cameras.md`](docs/cameras.md).

## Screenshots

<table>
  <tr>
    <td align="center"><img src="docs/media/phone-cameras.png" width="180" alt="The cameras screen" /><br /><sub>Cameras</sub></td>
    <td align="center"><img src="docs/media/phone-live.png" width="180" alt="A camera's live view" /><br /><sub>Live view</sub></td>
    <td align="center"><img src="docs/media/phone-history.png" width="180" alt="History: events and their clips" /><br /><sub>Events</sub></td>
    <td align="center"><img src="docs/media/phone-add-camera.png" width="180" alt="Add camera" /><br /><sub>Add a camera</sub></td>
    <td align="center"><img src="docs/media/phone-plans.png" width="180" alt="Plans: Free and the optional cloud extras" /><br /><sub>Plans</sub></td>
  </tr>
</table>

<p align="center">
  <img src="docs/media/desktop.png" width="820" alt="The desktop app: the cameras beside a live view" />
  <br /><sub>The desktop app.</sub>
</p>

All pictures are from demo mode, with illustrated cameras. The optional
paid extras on the Plans screen (Camstead Plus, cloud recording) aren't on
sale yet.

## Quick start

**1. Set up a hub.** Pick one device that stays on at home, on the same
network as your cameras:

| You have | Do this | Guide |
|---|---|---|
| A Mac, Windows PC or Linux computer with a screen | Install the [Camstead app](https://mycamstead.com/download), open it and choose **Get started**. The app is the hub | [mycamstead.com/download](https://mycamstead.com/download) |
| A Raspberry Pi or Linux server | Download the hub and make it a service | [Raspberry Pi and Linux](hub/README.md#raspberry-pi-and-linux) |
| A NAS or server with Docker | `docker compose up -d` in `hub/` | [Docker](hub/README.md#docker) |
| A Mac or Windows PC, without the app | Run `camstead-hub run` | [Mac and Windows](hub/README.md#mac-and-windows) |
| Home Assistant OS | Install the Camstead add-on | [Home Assistant](hub/DOCS.md) |
| A spare Android phone | In the app: **Get started**, then **Settings → This phone → Use as hub** | [mycamstead.com/hub](https://mycamstead.com/hub#android) |

**2. Get the app on your phone or computer.** See "Where to get it" above, or
[build it](app/README.md). **Try demo** on the first screen shows you around
with no hub and no cameras.

**3. Pair.** On the same Wi-Fi as the hub, tap **I have a hub** and scan the
QR code the hub shows. It works for 10 minutes; `camstead-hub pair` makes a
new one. No camera on this device? **Paste link** takes the `camstead://` link
printed under the code. The first device to pair becomes the owner and lets
the others in.

**4. Add your cameras.** Tap **Add camera**, pick one the hub found, or type
its address, and enter its password.

Something doesn't connect? [Start here](hub/README.md#it-doesnt-connect).
Never forward ports on your router: Camstead doesn't need it.

## Guides

| I want to | Read |
|---|---|
| Install, update, back up or fix a hub | [`hub/README.md`](hub/README.md) |
| Know if my camera works, and how well | [`docs/cameras.md`](docs/cameras.md) |
| Use Camstead with Home Assistant | [`hub/DOCS.md`](hub/DOCS.md) |
| Watch from away with my own VPN or server | [`cloud/selfhost/README.md`](cloud/selfhost/README.md) |
| Add a camera brand | [`docs/drivers.md`](docs/drivers.md) |
| Build the app | [`app/README.md`](app/README.md) |
| Fix something and send it | [`CONTRIBUTING.md`](CONTRIBUTING.md) |

## Supported cameras

- **Reolink** first: cameras, recorders and the Home Hub.
- **Any camera that speaks ONVIF or RTSP**, with presets for 94 brands.
- Brand drivers for Hikvision, Dahua, Tapo, UniFi Protect, HomeKit, Matter
  and more; bridges to Home Assistant, Frigate, Synology and Blue Iris.
- Add your own brand in any language: [`docs/drivers.md`](docs/drivers.md).

The full list, with what each one can do and how far it's been tested:
[`docs/cameras.md`](docs/cameras.md).

## Privacy and security

- Your phone pins the hub's certificate when it scans the pairing QR code.
- Camera passwords stay on the hub and are never logged. If you turn on
  cloud backup, they're inside it, encrypted with a code only you have.
- Away from home, video goes hub to phone, encrypted. A relay, when one is
  needed, can't see it.
- Alerts are encrypted on your hub for each phone.
- The hub works with no account. `--no-cloud` keeps it off the internet
  helper altogether.
- Report a vulnerability privately: [`SECURITY.md`](SECURITY.md).

## Licences

Each folder has one licence ([ADR 0105](docs/decisions/0105-mpl-hub-app-agpl-cloud.md)):

| Folder | Licence |
|---|---|
| `hub/`, `app/` and everything not listed below | MPL-2.0 ([`LICENSE`](LICENSE)) |
| `cloud/` | AGPL-3.0-only ([`cloud/LICENSE`](cloud/LICENSE)) |
| The driver kit (`hub/crates/camstead-driver-sdk`, `hub/crates/camstead-driver-types`, `hub/crates/camstead-driver-kit`, `hub/drivers/sample-python`) and `contracts/` | Apache-2.0 (each folder's `LICENSE`) |

Third-party code keeps its own licence ([`NOTICE`](NOTICE),
[`LICENSES/`](LICENSES)). The Camstead name and logo are trademarks and
aren't licensed.

## Contributing

Bug reports, camera reports and pull requests are welcome. Start with
[`CONTRIBUTING.md`](CONTRIBUTING.md): setup, checks, adding a camera brand
and the sign-off (no CLA).

---

Camstead is published by Lightning Studio LLC (Florida, USA).
Questions: support@mycamstead.com.
