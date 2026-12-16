# Home Assistant add-on — 2026-10-08

The add-on (`hub/config.yaml`, `build.yaml`, `DOCS.md`, root
`repository.yaml`) built and run the way the Supervisor would, on the owner's
Mac in a Colima VM (aarch64 Ubuntu 24.04, Docker 29.8), from `hub/` as the
build context. Not yet installed on a real Home Assistant.

| Check | Result |
|---|---|
| `docker build --build-arg RUNTIME=latest hub/` (what `build.yaml` sets) | builds; 72 MB aarch64 image, runs as root |
| `docker build hub/` (Docker, compose) | builds; still runs as uid 65532 (nonroot) |
| Run with a root-owned `/data` volume and `options.json` `{"cloud_url": …}`, `--network host` | starts; prints the pairing QR and link in the log; API on 8443; tries the rendezvous at the `cloud_url` from `options.json` |
| `curl -k https://127.0.0.1:8443/v1/hub` | `{"name":"Home","version":"0.1.0","cameraCount":0,"mode":"home",…}` |
| [frenck/action-addon-linter](https://github.com/frenck/action-addon-linter) v2.21.1 on `hub/` | passes (after removing `boot: auto` and `options: {}`, which are defaults) |

## Found and fixed

The first run exited with `unable to open database file: /data/hub.db`:
the image ran as distroless `nonroot`, but the Supervisor's `/data` belongs to
root, so every Home Assistant install would have failed. The Dockerfile now
takes `RUNTIME` (default `nonroot`); `build.yaml` sets `RUNTIME: latest`
(root) for the add-on only.
