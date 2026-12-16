#!/usr/bin/env bash
# Inside the app builder (desktop.sh linux): the Linux release build of
# /src/app (with the hub library desktop.sh put in its native/ folder), its
# AppDir and /out/camstead-<version>-linux-x86_64.AppImage.
#
# What the AppImage carries and what it takes from the system (README.md
# here, "Linux"):
# - its own: the app, Flutter's engine, the plugins, libwebrtc, the hub
#   library, and every library they link that GTK 3 doesn't: libmpv with
#   FFmpeg and libplacebo (built in the builder, LGPL), libsecret, and
#   libayatana-appindicator3 for the tray (loaded at run time, LGPL), each a
#   separate .so, the others from Ubuntu 22.04;
# - the system's: glibc, libstdc++, GTK 3 and everything it links (GLib,
#   Pango, Cairo, X11, Wayland, fontconfig…), the graphics drivers (GL, EGL,
#   GBM, DRM, Vulkan), udev and the sound server's libpulse and ALSA.
set -euo pipefail
: "${VERSION:?}" "${BUILD:?}" "${SOURCE_DATE_EPOCH:?}"
APP=/src/app
NAME=camstead-$VERSION-linux-x86_64.AppImage
ID=com.mycamstead.app
so=$APP/packages/camstead_hub_native/native/linux-x64/libcamstead_embed.so
[ -f "$so" ] || { echo "no $so (desktop.sh linux builds it first)" >&2; exit 1; }
cd "$APP"
flutter --version | sed -n 1p
flutter pub get --enforce-lockfile > /dev/null
flutter build linux --release --dart-define-from-file=env/release.json \
  --build-name="$VERSION" --build-number="$BUILD"
bundle=$APP/build/linux/x64/release/bundle
[ -f "$bundle/lib/libcamstead_embed.so" ] || { echo "the hub library isn't in $bundle/lib" >&2; exit 1; }

dir=/work/AppDir
rm -rf "$dir"
mkdir -p "$dir/usr/lib" "$dir/usr/share/applications" "$dir/usr/share/doc/camstead"
cp -a "$bundle" "$dir/usr/lib/camstead"
lib=$dir/usr/lib/camstead/lib

# --- Libraries from the system, never bundled -------------------------------
# By name, the same on every distribution (a library GTK happens to load
# here may have another name elsewhere: Ubuntu's gdk-pixbuf loads
# libjpeg.so.8, Debian's libjpeg.so.62, so libjpeg is bundled):
# - GTK 3 and the core it loads (GLib, Pango, Cairo, ATK, HarfBuzz,
#   fontconfig, X11, Wayland…): every desktop that shows a GTK or Flutter
#   window has them, and a copy of GLib or GTK in the AppImage would load
#   the system's GIO and GTK modules, built for another version (libepoxy,
#   libpng and zstd, which GTK loads too, are bundled when the app's own
#   libraries need them: NixOS's appimage-run doesn't have them);
# - glibc and the C++ runtime (the newest symbols are checked below);
# - the machine's graphics drivers (GL, EGL, GBM, DRM), udev, and its sound
#   server's client libraries (libpulse, ALSA).
declare -A system=()
for soname in \
  libgtk-3.so.0 libgdk-3.so.0 libgdk_pixbuf-2.0.so.0 libglib-2.0.so.0 libgobject-2.0.so.0 \
  libgio-2.0.so.0 libgmodule-2.0.so.0 libgthread-2.0.so.0 libpango-1.0.so.0 libpangocairo-1.0.so.0 \
  libpangoft2-1.0.so.0 libcairo.so.2 libcairo-gobject.so.2 libatk-1.0.so.0 libatk-bridge-2.0.so.0 \
  libatspi.so.0 libharfbuzz.so.0 libfontconfig.so.1 libfreetype.so.6 libfribidi.so.0 \
  libpixman-1.so.0 libz.so.1 libexpat.so.1 libffi.so.8 libpcre2-8.so.0 libmount.so.1 \
  libblkid.so.1 libselinux.so.1 libdbus-1.so.3 libsystemd.so.0 libudev.so.1 libgcrypt.so.20 \
  libgpg-error.so.0 liblzma.so.5 \
  libX11.so.6 libXext.so.6 libXrender.so.1 libXi.so.6 libXrandr.so.2 libXinerama.so.1 libXfixes.so.3 \
  libXcursor.so.1 libXdamage.so.1 libXcomposite.so.1 libXau.so.6 libXdmcp.so.6 libxcb.so.1 \
  libxcb-render.so.0 libxcb-shm.so.0 libxkbcommon.so.0 libwayland-client.so.0 libwayland-cursor.so.0 \
  libwayland-egl.so.1 \
  ld-linux-x86-64.so.2 linux-vdso.so.1 libc.so.6 libm.so.6 libdl.so.2 libpthread.so.0 \
  librt.so.1 libresolv.so.2 libutil.so.1 libanl.so.1 libmvec.so.1 libstdc++.so.6 libgcc_s.so.1 \
  libGL.so.1 libEGL.so.1 libGLX.so.0 libGLdispatch.so.0 libOpenGL.so.0 libGLESv2.so.2 \
  libgbm.so.1 libdrm.so.2 \
  libpulse.so.0 libpulse-simple.so.0 libasound.so.2; do
  system[$soname]=1
done

# --- Everything else the app links, copied beside it ------------------------
# Every ELF file in the bundle, then what each one needs (DT_NEEDED), as the
# loader would find it here; a library of the system's isn't followed.
declare -A where=() bundled=() source_of=()
roots=("$dir/usr/lib/camstead/camstead")
while IFS= read -r f; do roots+=("$f"); done < <(find "$lib" -name '*.so*' -type f ! -name libapp.so | sort)
for f in "${roots[@]}"; do
  bundled[$(basename "$f")]=1
  while read -r soname path; do [ -n "$path" ] && where[$soname]=$path; done \
    < <(ldd "$f" | awk '$2 == "=>" && $3 ~ /^\// {print $1, $3}')
done
needed() { readelf -d "$1" | sed -n 's/.*(NEEDED).*Shared library: \[\(.*\)\]/\1/p'; }
# A library the loader's cache knows (one ldd of the bundle didn't reach).
ldconfig -p > /tmp/ld.cache
lookup() { awk -v n="$1" '$1 == n && /x86-64/ {print $NF; exit}' /tmp/ld.cache; }
# The tray's libraries, loaded by the runner at run time (desktop_hub.cc).
queue=(/usr/lib/x86_64-linux-gnu/libayatana-appindicator3.so.1)
[ -f "${queue[0]}" ] || { echo "no libayatana-appindicator3 in the builder" >&2; exit 1; }
copied=()
copy() {
  local src=$1 soname
  soname=$(basename "$src")
  [ -n "${bundled[$soname]:-}" ] && return 0
  bundled[$soname]=1
  source_of[$soname]=$src
  cp -L "$src" "$lib/$soname"
  chmod 644 "$lib/$soname"
  copied+=("$soname")
  queue+=("$lib/$soname")
}
for f in "${roots[@]}"; do queue+=("$f"); done
missing=()
while [ ${#queue[@]} -gt 0 ]; do
  f=${queue[0]}
  queue=("${queue[@]:1}")
  case $f in "$dir"/*) ;; *) copy "$f"; continue ;; esac
  for soname in $(needed "$f"); do
    [ -n "${system[$soname]:-}" ] && continue
    [ -n "${bundled[$soname]:-}" ] && continue
    path=${where[$soname]:-}
    if [ -z "$path" ]; then
      path=$(lookup "$soname")
    fi
    [ -n "$path" ] || { missing+=("$soname (needed by $(basename "$f"))"); continue; }
    copy "$path"
  done
done
[ ${#missing[@]} -eq 0 ] || { printf 'not found: %s\n' "${missing[@]}" >&2; exit 1; }
# Each library that needs another one here (a copied one, Flutter's engine)
# finds it beside itself, with no LD_LIBRARY_PATH (which would reach the
# browser and every other program the app opens). A RUNPATH serves only
# its own file's needs, so the plugins get one too, not only the runner.
for f in "$lib"/*.so*; do
  for soname in $(needed "$f"); do
    if [ -n "${bundled[$soname]:-}" ]; then
      [ "$(patchelf --print-rpath "$f")" = '$ORIGIN' ] || patchelf --set-rpath '$ORIGIN' "$f"
      break
    fi
  done
done
echo "bundled ${#copied[@]} libraries: ${copied[*]}"

# --- Their licences and sources ----------------------------------------------
# libmpv, FFmpeg and libplacebo, built in the builder (/opt/mpv): their
# sources and licences. Every other bundled library: its Ubuntu package,
# version and copyright file (the sources of those versions are on
# Launchpad).
notices=$dir/usr/share/doc/camstead/third-party
mkdir -p "$notices"
cp /opt/mpv/share/licenses/* "$notices/"
# The package that installed a file, under /lib or /usr/lib (usrmerge: dpkg
# knows only the path its package shipped), through symlinks.
owner() {
  local p
  for p in "$1" "$(readlink -f "$1")"; do
    for q in "$p" "${p/#\/usr\/lib\//\/lib\/}" "${p/#\/lib\//\/usr\/lib\/}"; do
      dpkg -S "$q" 2> /dev/null | sed -n '1s/:.*//p' | grep . && return 0
    done
  done
  return 0
}
{
  echo "libmpv, FFmpeg and libplacebo in this AppImage are built from these sources"
  echo "(all LGPL-2.1-or-later; licences in third-party/):"
  sed 's/^/  /' /opt/mpv/share/licenses/SOURCES.txt
  echo
  echo "The other libraries come from Ubuntu 22.04 (jammy), as built by Ubuntu."
  echo "Each package's copyright and licence is in third-party/<package>.copyright;"
  echo "its source is at https://launchpad.net/ubuntu/+source/<source>/<version>."
  echo
  printf '%-40s %-36s %-28s %s\n' library package source version
  for soname in $(printf '%s\n' "${copied[@]}" | sort); do
    case ${source_of[$soname]} in
      /opt/mpv/*)
        printf '%-40s %s\n' "$soname" "built from source (above)"
        continue
        ;;
    esac
    pkg=$(owner "${source_of[$soname]}")
    [ -n "$pkg" ] || { echo "no package owns ${source_of[$soname]}" >&2; exit 1; }
    ver=$(dpkg-query -W -f '${Version}' "$pkg")
    srcpkg=$(dpkg-query -W -f '${source:Package}' "$pkg")
    printf '%-40s %-36s %-28s %s\n' "$soname" "$pkg" "$srcpkg" "$ver"
    cp -f "/usr/share/doc/$pkg/copyright" "$notices/$pkg.copyright"
  done
} > "$dir/usr/share/doc/camstead/THIRD-PARTY-LIBRARIES.txt"
cp -r /src/LICENSE /src/NOTICE /src/LICENSES "$dir/usr/share/doc/camstead/"

# --- The AppImage's own files ------------------------------------------------
install -m 755 /release/AppRun "$dir/AppRun"
desktop=$dir/usr/share/applications/$ID.desktop
cp "$APP/linux/packaging/$ID.desktop" "$desktop"
desktop-file-validate "$desktop"
cp "$desktop" "$dir/$ID.desktop"
icon=$APP/linux/runner/resources/app_icon.png
for size in 16 24 32 48 64 128 256 512; do
  mkdir -p "$dir/usr/share/icons/hicolor/${size}x${size}/apps"
  convert "$icon" -resize "${size}x${size}" -strip "$dir/usr/share/icons/hicolor/${size}x${size}/apps/$ID.png"
done
cp "$dir/usr/share/icons/hicolor/256x256/apps/$ID.png" "$dir/$ID.png"
ln -s "$ID.png" "$dir/.DirIcon"

# --- The oldest systems it runs on ------------------------------------------
# The newest glibc and libstdc++ symbol versions any ELF file here needs:
# glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36; not RHEL 9's
# 2.34: Ubuntu's FFmpeg needs 2.35's hypot), and libstdc++ from GCC 12
# (GLIBCXX_3.4.30) or newer.
glibc=$(find "$dir" -type f \( -name '*.so*' -o -name camstead \) -exec readelf -V {} + 2> /dev/null |
  grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
glibcxx=$(find "$dir" -type f \( -name '*.so*' -o -name camstead \) -exec readelf -V {} + 2> /dev/null |
  grep -o 'GLIBCXX_[0-9.]*' | sort -uV | tail -1)
echo "newest symbols needed: $glibc, $glibcxx"
case $glibc in GLIBC_2.3[6-9] | GLIBC_2.[4-9]*) echo "needs $glibc: newer than Ubuntu 22.04's 2.35" >&2; exit 1 ;; esac
du -sh "$dir" | sed 's/\t.*/ unpacked/'

# --- Pack ---------------------------------------------------------------------
find "$dir" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
rm -f "/out/$NAME"
# mksquashfs reads SOURCE_DATE_EPOCH itself (the commit's time on every
# file and the image), and -all-root makes every file root's.
ARCH=x86_64 "$APPIMAGETOOL" --no-appstream --runtime-file "$APPIMAGE_RUNTIME" \
  --comp zstd --mksquashfs-opt -all-root \
  "$dir" "/out/$NAME"
chmod 755 "/out/$NAME"
ls -l "/out/$NAME"
