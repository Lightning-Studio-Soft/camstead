#!/usr/bin/env bash
# Which of ci.yml's jobs a change needs, from the paths it changes
# (CONTRIBUTING.md "Pull requests", agent-notes/cloud-and-release.md "CI and the merge queue").
#
#   git diff --no-renames --name-only <base> <head> | tools/ci/changes.sh
#   tools/ci/changes.sh --queue < paths          # the merge queue: the same folders, on every system
#   tools/ci/changes.sh --caches < paths         # a push to main the queue checked: the caches it changed
#   tools/ci/changes.sh --all                    # every job (a run by hand, or no diff to read)
#   tools/ci/changes.sh --unlisted < paths       # the paths no rule names (tools/ci/changes_test.sh)
#
# Prints one `<job>=true|false` line per job, for $GITHUB_OUTPUT:
#   hub      hub (linux): make check, cargo deny
#   hub_os   hub (macos) and hub (windows)
#   cloud    cloud: make check, cargo deny, DynamoDB Local integration tests, local e2e
#   app      app: l10n, build_runner, analyze, unit/widget/golden tests
#   site     site: media, build, the CloudFront redirect function
#   images   images: the hub's and the self-hosted helper's containers
# On stderr it says, per path, what it needs.
#
# A pull request runs the jobs of the table below, on Linux (hub_os only for
# the changes likeliest to break one system: see the table). The merge queue
# runs the same jobs, with the hub on all three systems, and every job for a
# path everything shares ($shared): so the macOS and Windows hub runs happen
# once, in the queue, and a docs-only change runs no job at all. A push to
# main that bypassed the queue runs what the queue would have (`--queue`).
#
# The table decides; the first rule a path matches wins. A path that no rule
# names runs every job, and tools/ci/changes_test.sh fails until a rule names
# it, so a new folder is a decision, not a silent skip.
set -euo pipefail

jobs="hub hub_os cloud app site images"

# What every job builds on: the workflows and their actions, these scripts,
# the dev shell, the Rust and Flutter toolchains, the workspaces' manifests
# and lock files. The merge queue runs every job for them.
shared='^(\.github/(workflows|actions)/|tools/ci/|flake\.(nix|lock)$|(hub|cloud)/(Cargo\.(toml|lock)|rust-toolchain\.toml)$|(hub|cloud)/\.cargo/|app/\.fvmrc$)'

# <ERE over the repo-relative path>  <a pull request's jobs, or - for none>
# - hub_os on a pull request: the toolchain, dependencies, build scripts,
#   vendored code and anything platform-specific (a hub .rs file whose text
#   names a platform, cfg(windows), target_os…, adds it below): a break
#   there shows on the pull request rather than ejecting it from the queue.
#   The rest of the hub is the same code everywhere: Linux checks it on the
#   pull request, the queue on all three.
# - images: what the containers are built from beyond the code that hub
#   (linux) and cloud already compile: Dockerfiles, their ignore files, the
#   lock files (a new dependency can need a system library), the helper's
#   compose file, and the licence files they copy.
rules='
^\.github/workflows/ci\.yml$                                  hub hub_os cloud app site images
^tools/ci/                                                    hub hub_os cloud app site images
^\.github/                                                    -
^tools/(check_aws_free\.sh|aws-free-paths)$                   hub cloud
^tools/                                                       -
^flake\.(nix|lock)$                                           -
^contracts/fixtures/                                          hub cloud app
^contracts/                                                   -
^hub/.*\.md$                                                  -
^hub/(Cargo\.lock|Dockerfile|\.dockerignore)$                 hub hub_os images
^hub/(Cargo\.toml|rust-toolchain\.toml|Makefile|clippy\.toml|deny\.toml)$   hub hub_os
^hub/\.cargo/                                                 hub hub_os
^hub/vendor/                                                  hub hub_os
^hub/crates/camstead-(core|alerts)/(Cargo\.toml|build\.rs)$   hub hub_os cloud
^hub/(.*/)?(Cargo\.toml|build\.rs)$                           hub hub_os
^hub/crates/camstead-(core|alerts)/                           hub cloud
^hub/                                                         hub
^cloud/.*\.md$                                                -
^cloud/(Cargo\.lock|\.dockerignore)$                          cloud images
^cloud/selfhost/                                              cloud images
^cloud/infra/site/                                            cloud site
^cloud/                                                       cloud
^app/.*\.md$                                                  -
^app/assets/(icon|fonts)/                                     app site
^app/                                                         app
^site/.*\.md$                                                 -
^site/                                                        site
^(NOTICE|LICENSE)$                                            app images
^LICENSES/                                                    images
^docs/                                                        -
^agent-notes/                                                 -
^[^/]+\.md$                                                   -
^(\.gitignore|repository\.yaml)$                              -
'

# A hub source file that only some systems compile.
platform_re='cfg(_attr)?!?\((.*[^a-z_])?(windows|unix|target_os|target_family|target_vendor|target_env)([^a-z_]|$)|::os::(unix|windows)'

mode=pr
case "${1:-}" in
  --all) mode=all ;;
  --caches) mode=caches ;;
  --queue) mode=queue ;;
  --unlisted) mode=unlisted ;;
  "") ;;
  *) echo "usage: tools/ci/changes.sh [--queue|--caches|--all|--unlisted] < paths" >&2; exit 2 ;;
esac

emit() { # the jobs that are on, as one line each
  local job
  for job in $jobs; do
    if [[ " $1 " == *" $job "* ]]; then echo "$job=true"; else echo "$job=false"; fi
  done
}

if [ "$mode" = unlisted ]; then # one grep over every rule: fast over the whole tree
  patterns=()
  while read -r re _; do [ -n "$re" ] && patterns+=(-e "$re"); done <<< "$rules"
  grep -Ev "${patterns[@]}" || true
  exit 0
fi

if [ "$mode" = all ]; then
  echo "every job" >&2
  emit "$jobs"
  exit 0
fi

# The jobs the path in $1 needs: "-" for none, or "unlisted".
needs() {
  local re wants
  while read -r re wants; do
    [ -n "$re" ] || continue
    if [[ "$1" =~ $re ]]; then
      echo "$wants"
      return
    fi
  done <<< "$rules"
  echo unlisted
}

# A push to main saves the build caches that pull requests and the merge queue
# restore. Swatinem/rust-cache keeps only dependencies, keyed on Cargo.toml,
# Cargo.lock and the toolchain, and subosito/flutter-action keys on the
# Flutter version and pubspec.lock: a push that changes none of those would
# save nothing, so it runs nothing (the merge queue already checked that very
# commit).
cache_needs() {
  case "$1" in
    .github/workflows/ci.yml | tools/ci/*) echo "hub hub_os cloud app" ;;
    hub/Cargo.lock | hub/rust-toolchain.toml | hub/.cargo/* | hub/Cargo.toml | hub/*/Cargo.toml) echo "hub hub_os" ;;
    cloud/Cargo.lock | cloud/rust-toolchain.toml | cloud/.cargo/* | cloud/Cargo.toml | cloud/*/Cargo.toml) echo "cloud" ;;
    app/pubspec.lock | app/.fvmrc) echo "app" ;;
    *) echo - ;;
  esac
}

on=" "
while IFS= read -r path || [ -n "$path" ]; do
  path="${path%$'\r'}"
  [ -n "$path" ] || continue
  if [ "$mode" = caches ]; then
    wants="$(cache_needs "$path")"
  elif [ "$mode" = queue ] && [[ "$path" =~ $shared ]]; then
    wants="$jobs"
  else
    wants="$(needs "$path")"
    if [ "$wants" = unlisted ]; then
      echo "$path: no rule names it, so every job runs (add one to tools/ci/changes.sh)" >&2
      wants="$jobs"
    elif [[ "$path" =~ ^hub/.*\.rs$ ]] && [ -f "$path" ] && grep -Eq "$platform_re" "$path"; then
      wants="$wants hub_os"
    fi
    # The queue checks the hub on every system.
    [ "$mode" = queue ] && [[ " $wants " == *" hub "* ]] && wants="$wants hub_os"
  fi
  echo "$path: $wants" >&2
  for job in $wants; do
    [ "$job" = - ] || on+="$job "
  done
done

emit "$on"
