#!/usr/bin/env bash
# SHA256SUMS and release.json for every download in the version folder
# (desktop.sh sums), so the owner uploads exactly what was checked. The app
# reads release.json from https://mycamstead.com/downloads/app/latest/ once
# a day on a computer ("Update available", lib/core/updates/app_updates.dart;
# its fixture: contracts/fixtures/updates/release.json):
#   { "name": "camstead", "version": "0.1.0", "build": 23, "commit": "…",
#     "commitDate": "…", "builtAt": "…",
#     "files": [ { "file": "…", "platform": "linux-x86_64", "sha256": "…", "size": 1 } ] }
#   sums.sh <version folder>      (VERSION, BUILD, COMMIT, SOURCE_DATE_EPOCH from desktop.sh)
set -euo pipefail
: "${VERSION:?}" "${BUILD:?}" "${COMMIT:?}" "${SOURCE_DATE_EPOCH:?}"
cd "${1:?version folder}"
mapfile -t files < <(find . -maxdepth 1 -type f \( -name "camstead-$VERSION-*.dmg" \
  -o -name "camstead-$VERSION-*-setup.exe" -o -name "camstead-$VERSION-*.AppImage" \
  -o -name "camstead-$VERSION-*.apk" \) -printf '%f\n' | LC_ALL=C sort)
[ ${#files[@]} -gt 0 ] || { echo "nothing to sum in $(pwd)" >&2; exit 1; }
sha256sum "${files[@]}" > SHA256SUMS
{
  printf '{\n  "name": "camstead",\n  "version": "%s",\n  "build": %d,\n  "commit": "%s",\n' "$VERSION" "$BUILD" "$COMMIT"
  printf '  "commitDate": "%s",\n  "builtAt": "%s",\n  "files": [\n' \
    "$(date -u -d "@$SOURCE_DATE_EPOCH" +%Y-%m-%dT%H:%M:%SZ)" "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  n=${#files[@]}
  i=0
  for f in "${files[@]}"; do
    i=$((i + 1))
    plat=${f#camstead-"$VERSION"-}
    plat=${plat%.dmg}
    plat=${plat%-setup.exe}
    plat=${plat%.AppImage}
    plat=${plat%.apk}
    sep=,
    [ "$i" -eq "$n" ] && sep=
    printf '    { "file": "%s", "platform": "%s", "sha256": "%s", "size": %d }%s\n' \
      "$f" "$plat" "$(sha256sum "$f" | cut -d' ' -f1)" "$(stat -c %s "$f")" "$sep"
  done
  printf '  ]\n}\n'
} > release.json
echo "SHA256SUMS and release.json: ${#files[@]} files"
