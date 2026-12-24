# Camstead hub

The hub is the small program at home that talks to your cameras. It sends live
video, events and recordings to the Camstead app, and needs no account.

**On this page:** [Before you start](#before-you-start) ·
[Raspberry Pi and Linux](#raspberry-pi-and-linux) · [Docker](#docker) ·
[Mac and Windows](#mac-and-windows) · [Home Assistant](#home-assistant) ·
[Pair and add cameras](#pair-and-add-cameras) ·
[Update and go back](#update-and-go-back) · [Back up](#back-up) ·
[It doesn't connect](#it-doesnt-connect) ·
[Commands and settings](#commands-and-settings) · [Build it](#build-it)

## Before you start

- Use a device that stays on at home, on the same network as your cameras.
- Give it a fixed address: in your router, reserve its current one (often
  called "DHCP reservation"). Paired phones look for the hub there.
- Run one hub per computer. The desktop app's **Get started** makes that
  computer a hub too, so don't run both.
- If the device has a firewall, let your home network reach these two ports.
  Never forward them on your router.

| Port | Use |
|---|---|
| `8443/tcp` | The app's API (HTTPS; the app pins the hub's own certificate when it pairs) |
| `8555/udp` | Live video and two-way talk (WebRTC) |

## Raspberry Pi and Linux

You need a 64-bit system with glibc 2.34 or newer: Raspberry Pi OS (64-bit) 12,
Debian 12, Ubuntu 22.04 or later. Check with:

```bash
getconf LONG_BIT; getconf GNU_LIBC_VERSION
```

It should say 64, then 2.34 or higher. If a Raspberry Pi says 32, put Raspberry
Pi OS (64-bit) on its card with the [Raspberry Pi
Imager](https://www.raspberrypi.com/software/), which also turns on SSH. That
erases the card.

**1. Download the hub and check it.** This takes the newest version, for a
Raspberry Pi or a PC:

```bash
V=$(curl -s https://mycamstead.com/downloads/app/latest/release.json | sed -n 's/^ *"version": "\(.*\)",$/\1/p')
A=$(uname -m | sed 's/aarch64/arm64/')
curl -fO "https://mycamstead.com/downloads/hub/$V/camstead-hub-$V-linux-$A.tar.gz"
curl -fO "https://mycamstead.com/downloads/hub/$V/SHA256SUMS"
sha256sum -c --ignore-missing SHA256SUMS
tar xzf "camstead-hub-$V-linux-$A.tar.gz"
```

The check should say `OK`.

**2. Install it**, with a user of its own:

```bash
sudo install -m 755 "camstead-hub-$V-linux-$A/camstead-hub" /usr/local/bin/camstead-hub
sudo useradd --system --create-home --home-dir /var/lib/camstead --shell /usr/sbin/nologin camstead
sudo chmod 700 /var/lib/camstead
```

**3. Make it a service**, so it starts with the device. Copy all of this at
once:

```bash
sudo tee /etc/systemd/system/camstead-hub.service > /dev/null <<'EOF'
[Unit]
Description=Camstead hub
After=network-online.target
Wants=network-online.target

[Service]
User=camstead
ExecStart=/usr/local/bin/camstead-hub --data-dir /var/lib/camstead run
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
EOF
sudo systemctl daemon-reload
sudo systemctl enable --now camstead-hub
```

**4. Show a pairing code.** Make the window at least 40 lines tall:

```bash
sudo -u camstead camstead-hub --data-dir /var/lib/camstead pair
```

Then [pair and add cameras](#pair-and-add-cameras). Everything the hub keeps is
in `/var/lib/camstead`.

| To | Run |
|---|---|
| See if it's running | `systemctl status camstead-hub` |
| Read its log | `journalctl -u camstead-hub -e` |
| Open the firewall (`ufw`; use your own network's range) | `sudo ufw allow from 192.168.0.0/16 to any port 8443 proto tcp` and `sudo ufw allow from 192.168.0.0/16 to any port 8555 proto udp` |
| Set an option from the [list below](#commands-and-settings) | `sudo systemctl edit camstead-hub`, add `[Service]` and a line such as `Environment=CAMSTEAD_NO_CLOUD=true`, then `sudo systemctl restart camstead-hub` |
| Stop it for good | `sudo systemctl disable --now camstead-hub` |

## Docker

On Linux, with Docker and its compose plugin. Docker builds the image from
source the first time, which is slow on a small machine; on a Raspberry Pi the
[download above](#raspberry-pi-and-linux) is much quicker.

```bash
git clone --filter=blob:none --sparse https://github.com/Lightning-Studio-Soft/camstead.git
cd camstead
git sparse-checkout set hub      # only the hub's folder: the whole repository is large
cd hub
docker compose up -d
docker compose logs camstead-hub  # the pairing QR code, valid 10 minutes
```

A new code, later:

```bash
docker compose exec camstead-hub camstead-hub --data-dir /data pair
```

- [`docker-compose.yml`](docker-compose.yml) uses the host's network
  (`network_mode: host`): live video and finding cameras need it. Docker
  Desktop on a Mac or Windows PC doesn't give it your home network, so use
  [the hub itself](#mac-and-windows) there.
- The hub's data is in the Docker volume `hub_camstead-data`, kept when you
  update or restart.
- To use a folder of your own instead, the image's user (`65532`) must own it:
  `mkdir -p data && sudo chown 65532:65532 data`.

## Mac and Windows

The [Camstead app](https://mycamstead.com/download) is the easy way: install
it, open it and choose **Get started**. It runs this same hub, starts at login
and stays in the menu bar or tray.

Without the app, download the hub from
[mycamstead.com/hub](https://mycamstead.com/hub), unpack it and run it in a
terminal in that folder. It runs while the window is open.

| | Mac | Windows (PowerShell) |
|---|---|---|
| Start | `./camstead-hub run` | `.\camstead-hub.exe run` |
| New pairing code | `./camstead-hub pair` | `.\camstead-hub.exe pair` |
| Its data | `~/Library/Application Support/Camstead` | `%LOCALAPPDATA%\Camstead` |

- **Mac:** click **Allow** if macOS asks about incoming connections. If the
  firewall is on, allow `camstead-hub` in *System Settings → Network → Firewall
  → Options*.
- **Windows:** the download is signed by Lightning Studio LLC. SmartScreen may
  still stop it while the signature is new: choose **More info**, check the
  publisher's name, then **Run anyway**.
- **Windows:** phones reach the hub only when your home network is set to
  **Private**: *Settings → Network & internet → your network → Network profile
  type*. Allow **Private networks** when Windows asks, or run this as
  administrator:

  ```powershell
  New-NetFirewallRule -DisplayName "Camstead hub" -Direction Inbound -Program "C:\path\to\camstead-hub.exe" -Profile Private -Action Allow
  ```

  Keep it to Private, so the hub stays closed on a café's or hotel's network.

## Home Assistant

The add-on's guide, its options and MQTT: [`DOCS.md`](DOCS.md). A hub that runs
anywhere else shows up in Home Assistant too, with `--mqtt-url`
([topics](../contracts/mqtt.md)).

## Pair and add cameras

1. Put your phone on the same Wi-Fi as the hub and open Camstead.
2. Tap **I have a hub** and scan the QR code. Can't scan? Tap **Paste link**
   and paste the `camstead://pair?…` line printed under the code.
3. The first phone or computer becomes the owner. Later ones wait until the
   owner approves them.
4. Tap **Add camera**. Pick one the hub found, or type its address, then its
   user name and password. [Which cameras work](../docs/cameras.md).

A code works for 10 minutes. Lost the owner's phone? Add `--owner` to the
`pair` command: whoever scans that code becomes the owner.

To watch from away, choose a way in **Settings → Hub → Away from home**:
Camstead's free helper, [your own](../cloud/selfhost/README.md), or a VPN.

## Update and go back

Your cameras, phones and recordings stay. [Back up](#back-up) first: it's your
way back if something goes wrong.

| Hub | Update |
|---|---|
| Raspberry Pi, Linux | Repeat [steps 1 and 2](#raspberry-pi-and-linux) ("user already exists" is fine), then `sudo systemctl restart camstead-hub` |
| Docker | In `hub/`: `git pull && docker compose up -d --build` |
| Mac, Windows | Stop it (Ctrl+C), unpack the new download, run it |
| Home Assistant | **Update** on the add-on's page |
| The desktop app | Settings says when there's a new one; install it over the old |

**To go back**, install the older version the same way: in step 1 set `V` by
hand (`V=1.0.5`, say) and skip the line that looks it up. With Docker:
`git fetch origin tag v1.0.5 && git checkout v1.0.5 && docker compose up -d
--build` (`git checkout main` to come forward again). An older hub opens a newer
hub's data but ignores what it doesn't know, so settings from the newer version
may be missing. If it misbehaves, restore the backup you made before updating.

The versions and what changed:
[Releases](https://github.com/Lightning-Studio-Soft/camstead/releases). Check
yours with `camstead-hub --version`.

## Back up

The data folder holds everything: the hub's identity, paired phones, cameras
and their passwords, events and clips. Stop the hub first, and keep the backup
somewhere private, since it opens your cameras.

**Raspberry Pi, Linux:**

```bash
sudo systemctl stop camstead-hub
sudo tar -czf camstead-backup.tgz -C /var/lib camstead
sudo systemctl start camstead-hub
```

To leave recordings out, add `--exclude=camstead/clips` after `-czf
camstead-backup.tgz`. To restore, here or on a new device with the hub
installed:

```bash
sudo systemctl stop camstead-hub
sudo rm -rf /var/lib/camstead
sudo tar -xzf camstead-backup.tgz -C /var/lib
sudo chown -R camstead:camstead /var/lib/camstead
sudo systemctl start camstead-hub
```

**Docker**, in `hub/`:

```bash
docker compose stop
docker run --rm -v hub_camstead-data:/data -v "$PWD":/out docker.io/library/debian:12-slim tar -czf /out/camstead-backup.tgz -C /data .
docker compose start
```

To restore:

```bash
docker compose stop
docker run --rm -v hub_camstead-data:/data -v "$PWD":/out docker.io/library/debian:12-slim sh -c 'tar -tzf /out/camstead-backup.tgz > /dev/null && find /data -mindepth 1 -delete && tar -xzf /out/camstead-backup.tgz -C /data'
docker compose start
```

**Mac, Windows:** stop the hub and copy its data folder (the table
[above](#mac-and-windows)). **Home Assistant:** its own backups include the
add-on.

Never run two hubs from the same backup at once: they'd be the same hub to your
phones.

## It doesn't connect

**The phone can't reach the hub at home** ("Can't reach your hub"):

1. Is the hub running? Open `https://<the hub's address>:8443/v1/hub` in a
   browser on the hub's own device. The browser warns about the certificate,
   which is expected; go on, and it should show the hub's name and version.
2. Try the same address from another computer on the same Wi-Fi. If it works on
   the hub's device and not from there, it's the firewall
   ([Linux](#raspberry-pi-and-linux), [Mac and Windows](#mac-and-windows)), or
   the Wi-Fi keeps devices apart (a guest network, "AP isolation").
3. On an iPhone, turn on **Settings → Privacy & Security → Local Network →
   Camstead**.
4. Turn off a VPN on the phone, to try.
5. Did the hub's address change? `camstead-hub info` shows the one it has now
   (with the same `--data-dir`). Give it the old one back in your router, or
   scan a new code.

**"Code expired".** Codes last 10 minutes. Make a new one with `pair`.

**Connected, but no video.** `8555/udp` is closed on the hub's firewall.

**Away from home it doesn't connect.** The phone should say "Away" under
**Settings → Hub**. "Your hub is set to Home only" means no way in was chosen:
**Settings → Hub → Away from home**. The hub needs its internet connection.

**A camera isn't found, or says "Camera is offline".**

- The hub and the camera must be on the same network. Cameras on a guest
  network or another VLAN aren't found; type the address if the hub can reach
  it.
- Check the password in the maker's app. After a few wrong tries some cameras
  refuse every login for 5 to 30 minutes.
- Many brands need RTSP or ONVIF turned on in their own app first. Add camera
  says the step for each brand, and so does
  [`docs/cameras.md`](../docs/cameras.md).

**The hub doesn't start.** Read its log (`journalctl -u camstead-hub -e`,
`docker compose logs camstead-hub`):

| It says | Do this |
|---|---|
| "another hub on this computer answers on port 8443" | The desktop app or another `camstead-hub` is already the hub. Stop one |
| "another Camstead hub is using …" | The same, with the same data folder |
| "unable to open database file" | The hub's user can't write its data folder: check who owns it |
| `GLIBC_2.34' not found` | The system is too old for the download: see [what you need](#raspberry-pi-and-linux) |

Still stuck? Open a
[bug report](https://github.com/Lightning-Studio-Soft/camstead/issues/new/choose)
or email support@mycamstead.com. Take passwords, serial numbers and your public
address out of logs first.

## Commands and settings

| Command | Description |
|---|---|
| `camstead-hub run` | Start the hub server |
| `camstead-hub pair [--owner]` | Print a 10-minute pairing link & QR code (`--owner` transfers ownership on scan) |
| `camstead-hub info` | Show hub ID, certificate fingerprint, and configured ports |
| `camstead-hub devices` | List paired phones and computers |
| `camstead-hub unpair <id> \| --all` | Revoke one paired device or all devices |

Each option is a flag or an environment variable:

| Flag | Environment variable | Default | Purpose |
|---|---|---|---|
| `--data-dir <dir>` | `CAMSTEAD_DATA_DIR` | OS data dir | Database, identity keys, and local clips folder |
| `--port <port>` | `CAMSTEAD_PORT` | `8443` | HTTPS + WebSocket API port |
| `--udp-port <port>` | `CAMSTEAD_UDP_PORT` | `8555` | WebRTC media UDP port |
| `--advertise <addrs>` | `CAMSTEAD_ADVERTISE` | auto | Extra comma-separated hostnames/IPs (e.g. Tailscale MagicDNS) offered to paired apps |
| `--cloud-url <url>` | `CAMSTEAD_CLOUD_URL` | app choice | Force a specific [self-hosted helper](../cloud/selfhost/README.md) or cloud URL |
| `--no-cloud` | `CAMSTEAD_NO_CLOUD` | `false` | Disable all outbound rendezvous/relay connections (strictly LAN/VPN only) |
| `--turn <host:port>` | `CAMSTEAD_TURN` | none | Self-hosted `coturn` server address |
| `--turn-secret <secret>` | `CAMSTEAD_TURN_SECRET` | none | `coturn` `static-auth-secret` |
| `--stun <host:port>` | `CAMSTEAD_STUN` | public STUN | Custom STUN server(s), comma-separated |
| `--driver <cmd>` | `CAMSTEAD_DRIVERS` | none | External camera driver executable(s) ([`../docs/drivers.md`](../docs/drivers.md)) |
| `--mqtt-url <url>` | `CAMSTEAD_MQTT_URL` | none | MQTT broker URL (`mqtt://user@host:1883` or `mqtts://`) for Home Assistant |
| — | `CAMSTEAD_MQTT_PASSWORD` | none | MQTT broker password |
| `--dev-http <ip:port>` | — | off | Optional loopback web console (e.g. `127.0.0.1:8181`) for local development |

`camstead-hub --help` has the full list.

## Build it

You need Rust ([rustup](https://rustup.rs) picks the version in
[`rust-toolchain.toml`](rust-toolchain.toml)), CMake, a C/C++ compiler,
`pkg-config` and Python 3 (for the sample driver's tests). The packages for each
system, or Nix: [`CONTRIBUTING.md`](../CONTRIBUTING.md#2-get-the-tools).

```bash
make run            # the hub, with its data in .data/ and a local page at http://127.0.0.1:8181
make pair           # a pairing code for it
make demo           # demo cameras at http://127.0.0.1:8182, no camera needed
make check          # format, clippy and every test
make release        # the optimized binary: target/release/camstead-hub
```

On Windows with Visual Studio 2026, use CMake 4.2 or newer, or set
`CMAKE_GENERATOR="Visual Studio 17 2022"` if you have the 2022 Build Tools.

To add a camera brand: [`docs/drivers.md`](../docs/drivers.md).
