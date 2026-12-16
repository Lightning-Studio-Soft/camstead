# Cloud infra: DNS and the FTPS ingest's host
Read before changing `infra/dns`, `infra/ftps` or `infra/ftps-lightsail`, or running the `dns-*` and `ftps-*` make targets. Rule 9 and the deploy rows: the root `agent-notes/cloud-and-release.md`.

## Files in infra/

```
infra/         ssm-init.sh (a maintainer); dns/ = Terraform for the mycamstead.com Route 53 zone (state in the artifact bucket, terraform/dns.tfstate);
               ftps/ = Terraform for the FTPS ingest's host per env (ADR 0034; terraform/ftps-<env>.tfstate): EC2 arm64 +
               ftps[-<env>] A record, no Elastic IP, on demand; setup.sh.tftpl (first boot: swap, certbot, systemd
               unit, ondemand.py), fetch.py (token from SSM, binary from the artifact bucket), ondemand.py (on the host:
               the address at boot, the record parked at shutdown, off when idle), power.sh (start, stop, status),
               ondemand.sh (ondemand.py onto a running host), deploy.sh, on_host.sh (SSM Run Command; no SSH): dev;
               ftps-lightsail/ = the same service on Lightsail (prod; terraform/ftps-lightsail-<env>.tfstate):
               x86_64 nano_3_0 + static IP + A record, no AWS credentials on the box; setup.sh.tftpl (first
               boot, without token or binary), install.sh (on the host), deploy.sh and on_host.sh over SSH
               (ssh.sh: key private/aws/ftps/<env>-ssh, host keys pinned from Lightsail's API);
               site/ = Terraform for the website's S3 + CloudFront (make site-plan, site-apply);
               stores/ = asc_plans.sh, play_plans.sh, stripe_plans.sh: the store and Stripe products (a maintainer; dry run by default)
               r2/ = lifecycle.sh: the recording bucket's expiry rules per retention (a maintainer; dry run by default)
```

## DNS and FTPS commands

```bash
make dns-plan                   # Terraform plan for the mycamstead.com zone (infra/dns); read it, then
make dns-apply                  # apply that plan (a maintainer, or their agent under rule 9)
make dns-outputs                # zone id (HOSTED_ZONE for prod) and the nameservers to set at the registrar
make ftps-ssm ENV=dev           # the FTPS ingest's token (private/aws/ftps/<env>.json + SSM ftps; never overwritten)
make ftps-plan ENV=dev          # Terraform plan for its host (dev: infra/ftps; prod: infra/ftps-lightsail, which
                                # also makes the SSH key, ftps-ssh-key); read it, then make ftps-apply ENV=dev
make ftps-deploy ENV=dev        # build camstead-ftps (static musl: arm64 for EC2, x86_64 for Lightsail) and install it
make ftps-run ENV=dev CMD='…'   # a command on the host as root, through SSM (dev) or SSH (prod); no `$` in CMD
                                # Prod: CONFIRM_PROD=yes on ftps-ssm, ftps-apply and ftps-deploy (a maintainer's OK)
make ftps-start ENV=dev         # dev's host is stopped until used: start it, wait for its name and the service (~1 min)
make ftps-stop ENV=dev          # stop it now (it also stops itself after an hour without an upload)
make ftps-status ENV=dev        # stopped or running, its address, where its name points
make ftps-ondemand ENV=dev      # ondemand.py onto the running host (after changing it; setup.sh.tftpl runs once)
```

Build prod's binary from a clean tree: `cloud/agent-notes/build-and-deploy.md`
"Deploying".

## Dev's FTPS host on demand

**Removed 2026-12-05** (only prod costs money now):
`terraform destroy` of `infra/ftps` with ENV=dev (instance, disk, security
group, role, `ftps-dev` record) and the build under `ftps/dev/` in the
artifact bucket. Kept: SSM `/camstead/dev/ftps` (free; the dev stack
reads it) and the empty state `terraform/ftps-dev.tfstate`. Recreate
with `make ftps-plan ENV=dev`, read it, `make ftps-apply ENV=dev`, then
`make ftps-deploy ENV=dev` (uploads the build again). What follows is how
it works once recreated.

Dev's EC2 host (`infra/ftps`) runs only while someone uses it (2026-10-24):
stopped, it costs its 8 GB disk ($0.64 a month); running, $0.0092 an hour
(`t4g.nano` plus its public IPv4). Prod (Lightsail) is always on, and the
module keeps an EC2 prod on too (`idle_stop_minutes` is 0 there).

- **No fixed address.** Cameras are given the name (SSM `ftps`, the
  hub's `server` setting), never the IP. At every boot
  `camstead-ftps-address.service` (`ondemand.py up`) writes this boot's
  public IPv4 into `FTPS_PASSIVE_IP` and the A record, waits until Route 53
  has it, then the service starts. At shutdown it parks the record at
  `192.0.2.1` (TEST-NET-1), deleting the exact old value so a newer host's
  record is never parked; `make ftps-stop` parks it too if the host
  couldn't. The role may change only that record (A; UPSERT, DELETE,
  CREATE) and read change status. Terraform makes the record (TTL 60) and
  ignores its value.
- **Off when idle.** `camstead-ftps-idle.timer` checks every 5 minutes and
  powers off (the instance stops: `instance_initiated_shutdown_behavior`)
  after `IDLE_MINUTES` (`/etc/camstead-ftps/ondemand.conf`, from
  `idle_stop_minutes`, 60; `FTPS_IDLE_MINUTES=…` at `make ftps-plan`; 0
  never) without use. Use is a new connection to the passive ports (an nft
  counter, table `camstead_ftps_ondemand`), an open one, or a Session
  Manager shell. The window starts at `up` (each boot) and at `make
  ftps-start` on a running host (`ondemand.py touch`).
- **After a boot** `camstead-ftps-refresh.service` fetches a newer build
  or token and runs `certbot renew` (certbot's timer waits up to 12 hours,
  longer than the host may stay on). `make ftps-deploy` on a stopped host
  uploads the build; the host takes it when it starts.
- **Setup changes don't reach the host.** `user_data` (and the gzipped
  `user_data_base64`), the AMI and `associate_public_ip_address` (false
  while stopped: Traps) are in `ignore_changes`: bring a changed
  `ondemand.py` with `make ftps-ondemand ENV=dev`, or replace the host on
  purpose (`-replace`). The template is gzipped because with `ondemand.py`
  it passes EC2's 16 KB.
- **Tests:** a cold `make ftps-start` (55 s: new IP, record, service,
  refresh), TLS and a 530 from outside, and the idle poweroff with
  `systemd-run --on-active=5s camstead-ftps-ondemand idle --minutes 1`
  (stopped, record parked), 2026-10-25.

## Terraform state for the DNS zone

- **Terraform state for `infra/dns` lives in the artifact bucket**, which
  has no versioning. If `terraform/dns.tfstate` is ever lost, import the
  resources again (`terraform import aws_route53_zone.main <zone id>`, and
  so on) rather than applying from scratch: the zone has `prevent_destroy`,
  and a second zone would need new nameservers at the registrar.

## Traps: the FTPS ingest's host

The FTPS ingest's host (`infra/ftps`, ADR 0034, 2026-10-14):

- **EC2 descriptions refuse apostrophes.** A security group or rule
  description with "Let's" fails at apply time (`InvalidParameterValue`; the
  plan passes), after the resources before it were made: the first apply
  stopped twice half way. EC2 allows only `a-zA-Z0-9. _-:/()#,@[]+=&;{}!$*`.
- **`AmazonSSMManagedInstanceCore` allows `ssm:GetParameter(s)` on every
  parameter**, so with it alone the host could read every SecureString in the
  account (the R2 key, signing keys, anything else there). The role adds a
  `Deny` with `NotResource` = its own `/camstead/<env>/ftps`.
- **A 530 doesn't prove the cloud answered.** The ingest refuses a login the
  same way when its call to the cloud fails. The journal tells them apart:
  "the cloud didn't answer" (a WARN) versus only "refused login". To show the
  token itself works, send it with a body that isn't JSON: `400 bad_request`
  (past the token check) versus `401`.
- **PASV needs a login, and curl ignores the address it names.** To test what
  cameras do (PASV only, to the IP in the reply), use `curl --disable-epsv
  --no-ftp-skip-pasv-ip`. A real camera login on dev needs a store sandbox
  purchase, so the passive path was tested with a stub cloud on the host (a
  second `camstead-ftps` with `CLOUD_URL=http://127.0.0.1:…`).
- **libunftp at `info` prints the whole session (Debug) on every command**,
  about 15 KB an upload. The host runs `RUST_LOG=info,libunftp=warn`; set
  `info` in `/etc/camstead-ftps/env` (then restart) to see them. `Cloud`'s
  Debug hides the token, and the QA run's login password and token appear
  nowhere in that output.
- **The server speaks TLS 1.2 only** (libunftp's choice; `openssl s_client
  -tls1_3` gets a protocol alert). The test E1 Pro was checked with 1.2 and
  ECDHE-RSA, so the certificate is RSA (`--key-type rsa`). certbot's default
  ECDSA key would need ECDHE-ECDSA, which no camera was tried with.
- **`make ftps-run CMD='…'` eats every `$`** (2026-10-14): make exports
  command-line variables expanded, so `$(…)` became nothing and `"^$"` an
  unterminated quote on the host. Write `$$`, or pipe a script to the host
  (`ssh … sudo bash -s < script` with `infra/ftps-lightsail/ssh.sh`'s
  options).
- **An idle window counted from the boot powers off a host that has been up
  for days** (2026-10-24): installing the idle timer on a host up 10 days, its
  first check found no mark, counted from the boot, and powered it off a
  minute later. The window starts at `up` or the first check, never at the
  boot (`ondemand.py idle`).
- **A plan while dev's host is stopped replaced it** (2026-10-25, caught
  before an apply): the AWS provider reads `associate_public_ip_address` back
  as false when the instance has no address, and that attribute forces a
  replacement. It is in `ignore_changes`; keep it there, and read every
  `ftps-plan` for "must be replaced" before applying.
- **Port 21 sees internet scanners every few hours** (anonymous logins, TLS
  errors), so connections to it aren't use: an idle check would keep the host
  on for them. Passive connections need a login, so only they count.

## Traps: prod's FTPS host on Lightsail

Prod's FTPS host on Lightsail (`infra/ftps-lightsail`, 2026-10-14):

- **Lightsail names are unique across its resource types.** A key pair
  named `camstead-ftps-prod` made the static IP of the same name fail
  (`InvalidInputException: Some names are already in use`), after the key
  pair was made. The static IP is `<name>-ip`, the key pair `<name>-key`.
- **Lightsail runs the launch script inside its own `#!/bin/sh` script**
  (its SSH CA lines first, then ours, in
  `/var/lib/cloud/instance/user-data.txt`), so a `#!/bin/bash` line there
  is only a comment. `setup.sh.tftpl` is plain sh that writes the bash
  setup to a file and runs it.
- **A new instance's SSH host keys reach Lightsail's API about 7 minutes
  after it starts** (6.5 on prod): until then `get-instance-access-details`
  answers no `hostKeys`. `ssh.sh` waits for them; they matched an
  `ssh-keyscan` from outside. Port 22 doesn't need Lightsail's own range for
  it.
- **Lightsail has no arm64 plans**, so prod's binary is
  `x86_64-unknown-linux-musl`, cross-built like the arm64 one
  (`pkgsCross.musl64`'s gcc, exported as `CC_x86_64_unknown_linux_musl`
  in `flake.nix`, never in `packages`). `deploy.sh` refuses a binary
  that isn't x86-64.
- **The nano plan's "0.5 GB" is 412 MB usable** (about 215 MB free with
  the service running), like `t4g.nano`; 1 GB of swap is set up.
- **Both directions count against a plan's transfer** (Lightsail FAQ,
  2026-10-14), but only data out beyond it is billed. An upload counts
  twice: in from the camera, out to R2.
- **Lightsail's API prints times differently by CLI version** (the
  nixpkgs awscli: ISO 8601; the host's: epoch seconds), so `ssh.sh` keys
  its pin on the instance's id (the end of its ARN), not `createdAt`.
- **Build prod from a clean tree**: `cloud/agent-notes/build-and-deploy.md`
  "Deploying".
