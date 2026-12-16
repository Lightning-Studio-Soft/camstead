#!/usr/bin/env bash
# Installs what the cloud workspace needs beyond Rust (idempotent):
# Temurin JDK 21 and DynamoDB Local under ~/.local/share. cargo-lambda + zig
# are only needed for `make build`.
set -euo pipefail
LOCAL_SHARE="$HOME/.local/share"
JDK_URL="https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.12.1%2B1/OpenJDK21U-jdk_x64_linux_hotspot_21.0.12.1_1.tar.gz"
if [ ! -x "$LOCAL_SHARE/jdk-21/bin/java" ] && ! command -v java >/dev/null; then
  echo "installing Temurin JDK 21"
  mkdir -p "$LOCAL_SHARE/jdk-21"
  curl -sSfL "$JDK_URL" | tar -xz --strip-components=1 -C "$LOCAL_SHARE/jdk-21"
fi
dir="$LOCAL_SHARE/dynamodb-local"
if [ ! -f "$dir/DynamoDBLocal.jar" ]; then
  echo "installing DynamoDB Local"
  mkdir -p "$dir"
  curl -sSfL https://d1ni2b6xgvw0s0.cloudfront.net/v2.x/dynamodb_local_latest.tar.gz | tar -xz -C "$dir"
fi
command -v cargo-lambda >/dev/null || echo "note: cargo-lambda + zig are needed for 'make build' (cargo install cargo-lambda)"
echo "ok"
