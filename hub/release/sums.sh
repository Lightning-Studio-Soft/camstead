#!/usr/bin/env bash
# Inside the builder: SHA256SUMS and release.json for every download in
# /out (the version folder), so the owner uploads exactly what was checked.
set -euo pipefail
: "${VERSION:?}" "${COMMIT:?}" "${SOURCE_DATE_EPOCH:?}"
cd /out
mapfile -t files < <(find . -maxdepth 1 -type f \( -name "camstead-hub-$VERSION-*.tar.gz" -o -name "camstead-hub-$VERSION-*.zip" \) -printf '%f\n' | LC_ALL=C sort)
[ ${#files[@]} -gt 0 ] || { echo "nothing to sum in the version folder" >&2; exit 1; }
sha256sum "${files[@]}" > SHA256SUMS
{
  printf '{\n  "name": "camstead-hub",\n  "version": "%s",\n  "commit": "%s",\n' "$VERSION" "$COMMIT"
  printf '  "commitDate": "%s",\n  "builtAt": "%s",\n  "files": [\n' \
    "$(date -u -d "@$SOURCE_DATE_EPOCH" +%Y-%m-%dT%H:%M:%SZ)" "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  n=${#files[@]}
  i=0
  for f in "${files[@]}"; do
    i=$((i + 1))
    plat=${f#camstead-hub-"$VERSION"-}
    plat=${plat%.tar.gz}
    plat=${plat%.zip}
    sep=,
    [ "$i" -eq "$n" ] && sep=
    printf '    { "file": "%s", "platform": "%s", "sha256": "%s", "size": %d }%s\n' \
      "$f" "$plat" "$(sha256sum "$f" | cut -d' ' -f1)" "$(stat -c %s "$f")" "$sep"
  done
  printf '  ]\n}\n'
} > release.json
echo "SHA256SUMS and release.json: ${#files[@]} files"
