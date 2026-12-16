#!/usr/bin/env bash
# Inside the builder: packs /staging/<platform>/ into
# /out/camstead-hub-<version>-<platform>.tar.gz (.zip for Windows), with
# LICENSE, NOTICE, LICENSES/ (the MIT and Apache-2.0 texts) and the platform's README.txt. Same bytes for the same
# inputs (sorted names, the commit's time, owner 0, gzip -n).
#   package.sh linux-x86_64 linux-arm64 macos-arm64 macos-x86_64 windows-x86_64
set -euo pipefail
: "${VERSION:?}" "${SOURCE_DATE_EPOCH:?}"
for plat in "$@"; do
  os=${plat%%-*}
  bin=camstead-hub
  [ "$os" = windows ] && bin=camstead-hub.exe
  [ -f "/staging/$plat/$bin" ] || { echo "no /staging/$plat/$bin" >&2; exit 1; }
  name=camstead-hub-$VERSION-$plat
  stage=$(mktemp -d)
  mkdir "$stage/$name"
  install -m 755 "/staging/$plat/$bin" "$stage/$name/$bin"
  install -m 644 /src/LICENSE /src/NOTICE "$stage/$name/"
  mkdir "$stage/$name/LICENSES"
  install -m 644 /src/LICENSES/* "$stage/$name/LICENSES/"
  install -m 644 "/src/dist/README-$os.txt" "$stage/$name/README.txt"
  if [ "$os" = windows ]; then
    # Windows readers expect CRLF in a text file.
    # The glob expands inside the staged folder, not wherever this script runs from.
    (cd "$stage/$name" && for f in LICENSE NOTICE README.txt LICENSES/*; do sed -i 's/$/\r/' "$f"; done)
    find "$stage/$name" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
    rm -f "/out/$name.zip"
    (cd "$stage" && find "$name" -print | LC_ALL=C sort | zip -q -X -9 "/out/$name.zip" -@)
    echo "$name.zip"
  else
    tar --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
      -C "$stage" -cf - "$name" | gzip -n -9 > "/out/$name.tar.gz"
    echo "$name.tar.gz"
  fi
  rm -rf "$stage"
done
