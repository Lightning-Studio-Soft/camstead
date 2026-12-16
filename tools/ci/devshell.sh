#!/usr/bin/env bash
# tools/ci/devshell.sh <dev shell> <command> [args…]
# tools/ci/devshell.sh --export <dev shell>
#
# On the self-hosted NixOS runner (label camstead-linux), runs <command> inside
# the flake's dev shell <dev shell> (`rust`, `default`, `site`, `deploy`, …),
# which brings the pinned Rust, JDK, Android SDK, Flutter path and the rest;
# everywhere else (GitHub-hosted runners, the Mac, the PC) runs <command> as
# it is. `--export` instead hands the dev shell's environment to the job's
# later steps ($GITHUB_ENV, $GITHUB_PATH), and does nothing elsewhere.
#
# Only flake.nix, flake.lock and the Rust toolchain file go into a small flake
# in $RUNNER_TEMP, so the Nix store doesn't take a copy of the whole checkout on
# every job. (agent-notes/cloud-and-release.md "Self-hosted runners")
set -euo pipefail
export_env=false
if [ "${1:-}" = --export ]; then export_env=true; shift; fi
shell=${1:?usage: tools/ci/devshell.sh [--export] <dev shell> [<command> args…]}
shift
if [ "${RUNNER_ENVIRONMENT:-}" != self-hosted ] || [ "$(uname -s)" != Linux ] \
  || [ -n "${IN_NIX_SHELL:-}" ] || ! command -v nix >/dev/null; then
  $export_env && exit 0
  exec "$@"
fi
root=$(git rev-parse --show-toplevel)
flake="${RUNNER_TEMP:?}/devshell-flake"
mkdir -p "$flake/cloud"
cp "$root/flake.nix" "$root/flake.lock" "$flake/"
cp "$root/cloud/rust-toolchain.toml" "$flake/cloud/"
if ! $export_env; then
  exec nix develop "path:$flake#$shell" --command "$@"
fi

# --export: every variable the dev shell adds or changes, except the shell's
# own bookkeeping and the runner's; PATH's new entries go to $GITHUB_PATH.
nix develop "path:$flake#$shell" --command env -0 > "$RUNNER_TEMP/devshell.env"
added_path=()
while IFS= read -r -d '' kv; do
  k=${kv%%=*} v=${kv#*=}
  case "$k" in
    PATH)
      IFS=: read -r -a dirs <<< "$v"
      for d in "${dirs[@]}"; do
        case ":$PATH:" in *":$d:"*) ;; *) added_path+=("$d") ;; esac
      done
      continue ;;
    HOME | PWD | OLDPWD | SHLVL | _ | SHELL | TERM | TZ | LANG | LC_* | TMP | TMPDIR | TEMP | TEMPDIR \
      | NIX_BUILD_TOP | NIX_LOG_FD | SSL_CERT_FILE | NIX_SSL_CERT_FILE | SOURCE_DATE_EPOCH \
      | GITHUB_* | RUNNER_* | ACTIONS_* | INPUT_* | BASH_FUNC_* | *[!A-Za-z0-9_]*) continue ;;
  esac
  [ "${!k-}" = "$v" ] && [ -n "${!k+x}" ] && continue
  delim="DEVSHELL_$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
  printf '%s<<%s\n%s\n%s\n' "$k" "$delim" "$v" "$delim" >> "$GITHUB_ENV"
done < "$RUNNER_TEMP/devshell.env"
rm -f "$RUNNER_TEMP/devshell.env"
# $GITHUB_PATH puts each line ahead of the ones before it: write them last to first.
for ((i = ${#added_path[@]} - 1; i >= 0; i--)); do echo "${added_path[$i]}" >> "$GITHUB_PATH"; done
echo "dev shell '$shell': ${#added_path[@]} PATH entries, environment exported"
