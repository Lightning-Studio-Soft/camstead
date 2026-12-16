#!/bin/bash
# The Mac's cargo for the hub port check (README here): copied to
# ~/camstead-hub-port by ship.sh, run as `./mac_cargo.sh <cargo arguments>`.
# Its own target folder; rustup never installs a toolchain on its own.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
export RUSTUP_AUTO_INSTALL=0
export CARGO_TARGET_DIR="$HOME/camstead-hub-port/target"
export CARGO_INCREMENTAL=0
cd "$HOME/camstead-hub-port/src/hub" && exec cargo "$@"
