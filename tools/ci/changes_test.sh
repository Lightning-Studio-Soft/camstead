#!/usr/bin/env bash
# Tests tools/ci/changes.sh: what a change runs on a pull request, in the merge queue
# and on a push to main, and that every tracked file is named by a
# rule. Run from anywhere: bash tools/ci/changes_test.sh (ci.yml's `changes`
# job runs it first).
set -euo pipefail
root=$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)
script="$root/tools/ci/changes.sh"
fail=0

# A tree of its own, for the files whose text the script reads.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/hub/crates/camstead-onvif/src" "$work/hub/crates/camstead-core/src"
printf 'pub fn add(a: u8, b: u8) -> u8 { a + b }\n' > "$work/hub/crates/camstead-onvif/src/plain.rs"
printf '#[cfg(target_os = "windows")]\nfn only_here() {}\n' > "$work/hub/crates/camstead-onvif/src/win.rs"
printf '#[cfg(all(test, unix))]\nmod t {}\n' > "$work/hub/crates/camstead-core/src/unix.rs"
printf 'use std::os::windows::io::AsRawHandle;\n' > "$work/hub/crates/camstead-onvif/src/handle.rs"
printf '// the word windows in a comment, and cfg(test)\n#[cfg(test)]\nmod t {}\n' > "$work/hub/crates/camstead-onvif/src/word.rs"

# check <name> <mode or -> <expected "job=… …"> <paths…>
check() {
  local name=$1 mode=$2 want=$3 got
  shift 3
  if [ "$mode" = - ]; then
    got=$(cd "$work" && printf '%s\n' "$@" | bash "$script" 2> /dev/null | tr '\n' ' ')
  else
    got=$(cd "$work" && printf '%s\n' "$@" | bash "$script" "$mode" 2> /dev/null | tr '\n' ' ')
  fi
  local job
  for job in $want; do
    if [[ " $got " != *" $job "* ]]; then
      echo "FAIL $name: want $job, got: $got"
      fail=1
      return
    fi
  done
  echo "ok   $name"
}

none="hub=false hub_os=false cloud=false app=false site=false images=false"
every="hub=true hub_os=true cloud=true app=true site=true images=true"

check "docs only" - "$none" docs/STATUS.md agent-notes/qa.md README.md CONTRIBUTING.md
check "a workspace's notes" - "$none" hub/agent-notes/media.md app/agent-notes/layout.md cloud/AGENTS.md site/AGENTS.md
check "contracts' prose" - "$none" contracts/hub-api.md
check "other workflows and tools" - "$none" .github/workflows/release.yml .github/PULL_REQUEST_TEMPLATE.md tools/pr_screenshots.sh flake.lock
check "no paths" - "$none"
check "a hub file the same everywhere" - "hub=true hub_os=false cloud=false app=false site=false images=false" \
  hub/crates/camstead-onvif/src/plain.rs
check "a cfg(test) is not a platform" - "hub=true hub_os=false" hub/crates/camstead-onvif/src/word.rs
check "a hub file for one system" - "hub=true hub_os=true cloud=false images=false" hub/crates/camstead-onvif/src/win.rs
check "std::os::windows" - "hub=true hub_os=true" hub/crates/camstead-onvif/src/handle.rs
check "the core, unix-only code" - "hub=true hub_os=true cloud=true app=false" hub/crates/camstead-core/src/unix.rs
check "a deleted hub file" - "hub=true hub_os=false" hub/crates/camstead-onvif/src/gone.rs
check "hub dependencies" - "hub=true hub_os=true images=true cloud=false" hub/Cargo.lock
check "a hub crate's manifest" - "hub=true hub_os=true images=false" hub/crates/camstead-onvif/Cargo.toml
check "the core's manifest" - "hub=true hub_os=true cloud=true" hub/crates/camstead-core/Cargo.toml
check "the hub's Dockerfile" - "hub=true images=true app=false" hub/Dockerfile
check "the vendored nix crate" - "hub=true hub_os=true" hub/vendor/nix/src/lib.rs
check "a cloud change" - "cloud=true hub=false images=false site=false" cloud/crates/camstead-cloud-api/src/lib.rs
check "the self-hosted helper" - "cloud=true images=true hub=false" cloud/selfhost/docker-compose.yml
check "the site's CloudFront function" - "cloud=true site=true" cloud/infra/site/redirects.js
check "an app change" - "app=true hub=false cloud=false site=false" app/lib/main.dart
check "the app's icon" - "app=true site=true" app/assets/icon/icon.png
check "the website" - "site=true app=false hub=false" site/index.html
check "a fixture" - "hub=true cloud=true app=true site=false images=false hub_os=false" contracts/fixtures/hub/camera.json
check "the AWS-free check" - "hub=true cloud=true app=false" tools/check_aws_free.sh
check "NOTICE" - "app=true images=true hub=false" NOTICE
check "ci.yml" - "$every" .github/workflows/ci.yml
check "the CI scripts" - "$every" tools/ci/changes.sh
check "a new folder" - "$every" newthing/file.txt
check "by hand, or no diff" --all "$every"
check "queue: docs only" --queue "$none" docs/STATUS.md agent-notes/qa.md hub/agent-notes/media.md README.md
check "queue: a hub file the same everywhere" --queue "hub=true hub_os=true cloud=false app=false site=false images=false" \
  hub/crates/camstead-onvif/src/plain.rs
check "queue: the core" --queue "hub=true hub_os=true cloud=true app=false images=false" hub/crates/camstead-core/src/unix.rs
check "queue: a cloud change" --queue "cloud=true hub=false hub_os=false images=false" cloud/crates/camstead-cloud-api/src/lib.rs
check "queue: the self-hosted helper" --queue "cloud=true images=true hub=false" cloud/selfhost/Dockerfile
check "queue: the hub's Dockerfile" --queue "hub=true hub_os=true images=true cloud=false app=false" hub/Dockerfile
check "queue: an app change" --queue "app=true hub=false hub_os=false cloud=false images=false" app/lib/main.dart
check "queue: a fixture" --queue "hub=true hub_os=true cloud=true app=true site=false images=false" contracts/fixtures/hub/camera.json
check "queue: the website" --queue "site=true hub=false app=false" site/index.html
check "queue: a hub crate's manifest" --queue "hub=true hub_os=true cloud=false images=false" hub/crates/camstead-onvif/Cargo.toml
check "queue: hub's Cargo.lock is shared" --queue "$every" hub/Cargo.lock
check "queue: the hub workspace manifest" --queue "$every" hub/Cargo.toml
check "queue: cloud's Cargo.lock" --queue "$every" cloud/Cargo.lock
check "queue: a Rust toolchain" --queue "$every" cloud/rust-toolchain.toml
check "queue: Flutter's version" --queue "$every" app/.fvmrc
check "queue: the flake" --queue "$every" flake.lock
check "queue: any workflow" --queue "$every" .github/workflows/release.yml
check "queue: an action" --queue "$every" .github/actions/mac-signing/action.yml
check "queue: the rules" --queue "$every" tools/ci/changes.sh
check "queue: a new folder" --queue "$every" newthing/file.txt
check "queue: other tools" --queue "$none" tools/pr_screenshots.sh .github/PULL_REQUEST_TEMPLATE.md
check "main: docs" --caches "$none" docs/STATUS.md
check "main: hub code" --caches "$none" hub/crates/camstead-onvif/src/win.rs app/lib/main.dart
check "main: hub dependencies" --caches "hub=true hub_os=true cloud=false images=false" hub/Cargo.lock
check "main: cloud toolchain" --caches "cloud=true hub=false" cloud/rust-toolchain.toml
check "main: Flutter packages" --caches "app=true hub=false" app/pubspec.lock
check "main: ci.yml" --caches "hub=true hub_os=true cloud=true app=true site=false images=false" .github/workflows/ci.yml

# Every tracked file is named by a rule.
unlisted=$(cd "$root" && git ls-files | bash "$script" --unlisted)
if [ -n "$unlisted" ]; then
  echo "FAIL these tracked paths match no rule in tools/ci/changes.sh:"
  printf '  %s\n' $unlisted | head -20
  fail=1
else
  echo "ok   every tracked file is named by a rule"
fi

[ "$fail" = 0 ] && echo "changes_test: all passed"
exit "$fail"
