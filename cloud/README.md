# Camstead Cloud & Self-Hosted Helper

Optional cloud services and self-hosted remote-access helper for Camstead, written in Rust.

> **Looking to self-host remote access?** You do **not** need AWS, DynamoDB, or an account. Go straight to **[`selfhost/README.md`](selfhost/README.md)** to run `camstead-helper` + Caddy + `coturn` with Docker Compose on any small VPS, or use Tailscale/WireGuard with zero server at all.

Your hub and cameras work at home with **no internet and no account**. Everything in `cloud/` is strictly optional and never sees plaintext video or camera passwords:
- **Rendezvous (`wss://`)** introduces a paired phone/computer and hub so they can establish a direct WebRTC connection; offers and answers are signed with Ed25519 keys exchanged at pairing.
- **Push relay** delivers end-to-end encrypted motion, person, and doorbell alerts (and sealed alert thumbnails) to paired devices.
- **Accounts, homes, plans & cloud recording** power optional configuration backup, household invites, metered TURN fallback, and optional off-site encrypted clip storage on the hosted service at [mycamstead.com](https://mycamstead.com).

## Workspace Layout

| Folder | Licence | What it is |
|---|---|---|
| [`selfhost/`](selfhost/) | AGPL-3.0-only | **`camstead-helper`**: single-binary self-hosted rendezvous + push relay (zero AWS/DynamoDB dependencies, verified by `tools/check_aws_free.sh`), plus Docker Compose with Caddy and `coturn`. |
| `crates/{domain,platform,auth,rendezvous,relay,plans,homes}` | AGPL-3.0-only | Framework-agnostic HTTP/WebSocket handlers and domain logic shared by `camstead-helper`, the local dev server, and Lambda functions. |
| `local/` | AGPL-3.0-only | **`camstead-cloud`**: single-port local server (`http://127.0.0.1:8787`) running every cloud route and local test fake against DynamoDB Local or in-memory stores. |
| `e2e/` | AGPL-3.0-only | End-to-end HTTP and WebSocket test suite exercised against `camstead-cloud` locally or a deployed stack. |
| `crates/{aws,metering,commerce,recording,wiring}`, `functions/`, `template.yaml`, `infra/` | AGPL-3.0-only | Hosted Camstead Cloud adapters (AWS Lambda + API Gateway + DynamoDB + Cloudflare TURN/R2 + App Store / Google Play / Stripe). |

## Build & Test Locally (No AWS Account Needed)

### Prerequisites
- **Rust** (`rustup` automatically selects the pinned version from [`rust-toolchain.toml`](rust-toolchain.toml)), a C compiler, `cmake`, and `pkg-config` (or `nix develop ../.#rust` on Linux with Nix).
- **Optional (for DynamoDB Local integration & e2e tests):** Java 21 + DynamoDB Local. On Linux x86_64/arm64, run `tools/setup.sh` once to download both into `~/.local/share/`.

### Commands

```bash
# Format check, clippy (-D warnings), all unit tests, and the AWS-free boundary check
make check

# Build and run the self-hosted helper binary alone (no Java or DynamoDB needed)
cargo run -p camstead-selfhost

# Install JDK 21 + DynamoDB Local once (Linux), then run integration & e2e suites
tools/setup.sh
make test-integration
make e2e

# Start the full local cloud server with fakes on http://127.0.0.1:8787
make local
```

## Wire Contracts

All request/response schemas and cross-language test fixtures live under [`../contracts/`](../contracts/README.md) (Apache-2.0):
- [`signaling.md`](../contracts/signaling.md) — WebRTC rendezvous handshake and signed envelopes
- [`push.md`](../contracts/push.md) & [`alerts.md`](../contracts/alerts.md) — end-to-end encrypted push payloads
- [`accounts.md`](../contracts/accounts.md) & [`homes.md`](../contracts/homes.md) — sign-in, sessions, hub linking, and encrypted config backups
- [`plans.md`](../contracts/plans.md), [`purchases.md`](../contracts/purchases.md), [`relay.md`](../contracts/relay.md), & [`recording.md`](../contracts/recording.md) — optional hosted plans, TURN credentials, and cloud recording

## Licence

[`LICENSE`](LICENSE) — **GNU Affero General Public License v3.0 only (`AGPL-3.0-only`)**. See the root [`README.md`](../README.md#licences) and [`NOTICE`](../NOTICE) for how `cloud/` relates to the MPL-2.0 hub/app and Apache-2.0 contracts.
