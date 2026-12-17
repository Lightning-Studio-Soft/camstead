#!/usr/bin/env bash
# The README.txt inside each download (release.sh writes one per system):
#   readme.sh linux|macos|windows <version>
# Keep it true to hub/README.md.
set -euo pipefail
os=${1:?linux, macos or windows}
version=${2:?version}
case $os in
  linux)
    exe=./camstead-hub
    data='.data, in the folder you start it from
Pick a fixed one with --data-dir (for example
--data-dir ~/.local/share/camstead), and give pair the same one.'
    firewall='If a firewall is on (ufw, firewalld), allow both from your home
network.'
    stop='Ctrl+C.'
    extra='Keep it running
Started like this, it stops when you log out or close the window.
https://mycamstead.com/hub#linux has the steps to make it a service, or
to run it with Docker.'
    ;;
  macos)
    exe=./camstead-hub
    data='~/Library/Application Support/Camstead
Change it with --data-dir (or CAMSTEAD_DATA_DIR), and give pair the
same one.'
    firewall='If the macOS firewall is on, click Allow when macOS asks about
camstead-hub, or add it in System Settings > Network > Firewall > Options.'
    stop='Ctrl+C.'
    extra='If macOS says it cannot check it
Run this in the folder, then start it again:
xattr -d com.apple.quarantine camstead-hub'
    ;;
  windows)
    exe='.\camstead-hub.exe'
    data='%LOCALAPPDATA%\Camstead
Change it with --data-dir (or CAMSTEAD_DATA_DIR), and give pair the
same one.'
    firewall='Windows lets a phone in only when the home network is set to
Private. Set it in Settings > Network & internet > Wi-Fi > (your network)
properties, or Ethernet > Network profile type > Private network.
Then allow Private networks when Windows asks on the first start, or
run this in an administrator PowerShell:
New-NetFirewallRule -DisplayName "Camstead hub" -Direction Inbound -Program "<full path>\camstead-hub.exe" -Profile Private -Action Allow
Only Private: on a Public network (a cafe, a hotel) the hub stays closed
to other devices. Keep it that way.'
    stop='Ctrl+C or Ctrl+Break.'
    extra='If Windows SmartScreen stops it
Choose More info, then Run anyway. Or before unpacking, right-click the
zip, Properties, tick Unblock.'
    ;;
  *)
    echo "linux, macos or windows" >&2
    exit 2
    ;;
esac
cat <<EOF
Camstead hub $version
https://mycamstead.com/hub

The hub runs your cameras at home. Keep it on a computer that stays on,
on the same network as your cameras.

Start it
$exe run

The first start prints a QR code. In the Camstead app, tap Pair hub and
scan it from a phone on the same network. For another code (valid 10
minutes):
$exe pair

Your data
The database, keys and clips go in:
$data
The database and keys are readable by your user only.

What a phone needs
TCP 8443 (the app's API) and UDP 8555 (video), open from the home
network. $firewall

One hub per computer
If the Camstead app on this computer is the hub already (This computer),
this one says so and doesn't start: use one or the other.

Stopping
$stop

$extra

Licensed under MPL-2.0, the Mozilla Public License, version 2.0
(LICENSE); NOTICE lists the parts under other licences, and LICENSES/ has
the MIT and Apache-2.0 texts.
Source code: https://github.com/Lightning-Studio-Soft/camstead
Copyright 2026 Lightning Studio LLC (Florida, USA).
Help: support@mycamstead.com
EOF
