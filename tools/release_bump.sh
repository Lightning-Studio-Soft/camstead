#!/usr/bin/env bash
# The version change of a release, for its pull request (docs/RELEASING.md
# "Cutting a release"). Run it on a branch from the latest main:
#
#   tools/release_bump.sh patch|minor|major   X.Y.Z everywhere, build number +1
#   tools/release_bump.sh build               the same version, build number +1
#                                             (a store build of its own)
#
# Changes hub/Cargo.toml, hub/config.yaml (the Home Assistant add-on), both
# lockfiles and app/pubspec.yaml, and commits nothing. The website's download
# links aren't touched: they change once the files are up.
# Inside `nix develop .#rust` (cargo).
set -euo pipefail
bump=${1:-}
case "$bump" in patch | minor | major | build) ;; *) echo "usage: $0 patch|minor|major|build" >&2; exit 2 ;; esac
cd "$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)"
die() { echo "release_bump: $*" >&2; exit 1; }
files=(hub/Cargo.toml hub/Cargo.lock hub/config.yaml cloud/Cargo.lock app/pubspec.yaml)
git diff --quiet HEAD -- "${files[@]}" || die "these have changes already: ${files[*]}"

read -r old old_build < <(tools/release_version.sh)
version=$old
IFS=. read -r major minor patch <<< "$old"
case "$bump" in
  major) version="$((major + 1)).0.0" ;;
  minor) version="$major.$((minor + 1)).0" ;;
  patch) version="$major.$minor.$((patch + 1))" ;;
esac
build=$((old_build + 1))

sed -i "s/^version: $old+$old_build\$/version: $version+$build/" app/pubspec.yaml
if [ "$version" != "$old" ]; then
  # The workspace version, then each workspace's lockfile (hub's own crates,
  # and the hub crates the cloud uses): nothing else may move.
  sed -i "/^\[workspace.package\]/,/^\[/s/^version = \"$old\"$/version = \"$version\"/" hub/Cargo.toml
  sed -i "s/^version: \"$old\"\$/version: \"$version\"/" hub/config.yaml
  (cd hub && cargo update --workspace --quiet)
  (cd cloud && cargo update --workspace --quiet)
  bad=$(git diff -U0 -- hub/Cargo.lock cloud/Cargo.lock | grep -E '^[-+][^-+]' | grep -vE "^[-+]version = \"($old|$version)\"$" || true)
  [ -z "$bad" ] || die "the lockfiles changed more than the version:"$'\n'"$bad"
fi
[ "$(tools/release_version.sh)" = "$version $build" ] || die "the files don't say $version ($build) after the change"
git diff --stat -- "${files[@]}"
echo "$old ($old_build) -> $version ($build)"
