#!/usr/bin/env bash
# Prints the version and build number the sources hold, as "X.Y.Z N", and
# fails when the hub, its Home Assistant add-on and the app disagree.
set -euo pipefail
cd "$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)"
hub=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' hub/Cargo.toml)
addon=$(sed -n 's/^version: "\(.*\)"$/\1/p' hub/config.yaml)
app=$(sed -n 's/^version: *\([^ ]*\).*/\1/p' app/pubspec.yaml)
if ! [[ "$app" =~ ^[0-9]+\.[0-9]+\.[0-9]+\+[0-9]+$ ]] || [ "$hub" != "${app%%+*}" ] || [ "$addon" != "$hub" ]; then
  echo "release_version: the versions differ: hub/Cargo.toml $hub, hub/config.yaml $addon, app/pubspec.yaml $app" >&2
  exit 1
fi
echo "$hub ${app#*+}"
