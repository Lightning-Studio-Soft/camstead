# Source me: puts the cloud toolchain on PATH (cargo, JDK for DynamoDB Local).
# Only points at what tools/setup.sh installed, so it is safe on CI runners
# that bring their own.
if [ -z "${JAVA_HOME:-}" ] && [ -x "$HOME/.local/share/jdk-21/bin/java" ]; then
  export JAVA_HOME="$HOME/.local/share/jdk-21"
fi
for p in "${JAVA_HOME:+$JAVA_HOME/bin}" "$HOME/.local/bin" "$HOME/.cargo/bin"; do
  [ -n "$p" ] && [ -d "$p" ] && PATH="$p:$PATH"
done
export PATH
export DYNAMODB_LOCAL_DIR="${DYNAMODB_LOCAL_DIR:-$HOME/.local/share/dynamodb-local}"
