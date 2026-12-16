#!/usr/bin/env bash
# The Linux AppImage on clean systems with no display (README.md in the
# folder above): Debian 12 and Ubuntu 22.04 containers with only what a
# desktop always has (GTK 3, GL, EGL and GL ES, libpulse, ALSA).
#   docs/qa/2026-10-27-desktop-release/linux/containers.sh <the .AppImage> <out dir>
# For each system it checks, inside the unpacked AppImage:
# - every ELF file finds every library it links (ldd: no "not found");
# - the app, libmpv and the tray's library resolve every symbol (ldd -r);
# - AppRun starts the app with every symbol bound at once (LD_BIND_NOW=1)
#   and it gets as far as GTK asking for a display;
# - that first start wrote the launcher (camstead:// links) for $APPIMAGE,
#   and --remove-desktop-file removes it.
# The AppImage is unpacked with unsquashfs (from its ELF part's end) in the
# release builder: running it would go to this machine's AppImage binfmt
# handler (NixOS's appimage-run), which the containers don't have.
# DOCKER_CONFIG and REGISTRY_AUTH_FILE: an empty config (hub/release/README.md "Docker").
set -euo pipefail
image=$(cd "$(dirname "${1:?the AppImage}")" && pwd)/$(basename "$1")
out=${2:?an output folder}
mkdir -p "$out"
out=$(cd "$out" && pwd)
dir=$(mktemp -d)
trap 'docker run --rm -v "$dir:/x" docker.io/library/debian:12 rm -rf /x/AppDir > /dev/null 2>&1; rm -rf "$dir"' EXIT
docker run --rm -v "$image:/in/camstead.AppImage:ro" -v "$dir:/x" camstead-app-release-builder:3.47.5 bash -c '
  off=$(readelf -h /in/camstead.AppImage | awk "/Start of section headers/{s=\$5} /Size of section headers/{z=\$5} /Number of section headers/{n=\$5} END{print s+z*n}")
  unsquashfs -q -n -o "$off" -d /x/AppDir /in/camstead.AppImage && chmod -R a+rX /x/AppDir'

check='
set -u
. /etc/os-release
echo "== $PRETTY_NAME, glibc $(ldd --version | sed -n "1s/.* //p")"
apt-get update -qq > /dev/null
apt-get install -y -qq --no-install-recommends libgtk-3-0 libgl1 libegl1 libgles2 libgbm1 libpulse0 libasound2 > /dev/null 2>&1
echo "== installed: libgtk-3-0 libgl1 libegl1 libgles2 libgbm1 libpulse0 libasound2 (and what they need)"
app=/app/usr/lib/camstead
fail=0
n=0
for f in $(find /app -type f \( -name "*.so*" -o -name camstead \)); do
  n=$((n + 1))
  missing=$(ldd "$f" 2>&1 | grep "not found" || true)
  if [ -n "$missing" ]; then echo "MISSING in $f: $missing"; fail=1; fi
done
echo "== ldd: $n ELF files, every library found: $([ $fail = 0 ] && echo yes || echo NO)"
for f in "$app/camstead" "$app"/lib/libmpv.so.* "$app/lib/libayatana-appindicator3.so.1" "$app/lib/libsecret-1.so.0"; do
  undefined=$(ldd -r "$f" 2>&1 | grep -c "undefined symbol" || true)
  echo "== ldd -r $(basename "$f"): $undefined undefined symbols"
  [ "$undefined" = 0 ] || { ldd -r "$f" 2>&1 | grep "undefined symbol" | head -5; fail=1; }
done
mkdir -p /tmp/home
start=$(HOME=/tmp/home APPIMAGE=/opt/Camstead.AppImage LD_BIND_NOW=1 timeout 20 /app/AppRun 2>&1; echo "exit=$?")
echo "$start" | sed "s/^/   /" | head -6
if echo "$start" | grep -q "cannot open display"; then
  echo "== start (LD_BIND_NOW=1, no display): every symbol bound, stopped at GTK asking for a display"
else
  echo "== start: FAILED"; fail=1
fi
d=/tmp/home/.local/share/applications/com.mycamstead.app.desktop
if grep -qx "Exec=\"/opt/Camstead.AppImage\" %u" "$d" && grep -qx "MimeType=x-scheme-handler/camstead;" "$d" \
  && [ -f /tmp/home/.local/share/icons/hicolor/256x256/apps/com.mycamstead.app.png ]; then
  echo "== launcher written for \$APPIMAGE, with camstead:// links and the icon:"
  sed "s/^/   /" "$d"
else
  echo "== launcher: MISSING"; fail=1
fi
HOME=/tmp/home /app/AppRun --remove-desktop-file | sed "s/^/   /"
[ ! -e "$d" ] && echo "== --remove-desktop-file: removed" || { echo "== --remove-desktop-file: STILL THERE"; fail=1; }
echo "== result: $([ $fail = 0 ] && echo pass || echo FAIL)"
exit $fail
'
status=0
for img in docker.io/library/debian:12 docker.io/library/ubuntu:22.04; do
  name=$(echo "${img##*/}" | tr ':' '-')
  docker run --rm -v "$dir/AppDir:/app:ro" "$img" bash -c "$check" > "$out/$name.txt" 2>&1 || status=1
  cat "$out/$name.txt"
done
exit $status
