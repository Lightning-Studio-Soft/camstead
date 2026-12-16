# Sample camera driver in Python

A complete external driver for the Camstead hub in one file, standard
library only (Python 3.7+). It's a **test pattern camera**:

- its video is any RTSP stream you give it (`mainUrl`, or
  `SAMPLE_RTSP_URL`); in QA, ffmpeg's `testsrc2` through mediamtx;
- its snapshot is a fixed 32×18 JPEG of that pattern;
- after `subscribe` it reports motion every few seconds, then all clear;
- PTZ, the siren and privacy mode are pretend: they only log to stderr.

Copy it to start a driver for a real brand: replace the test pattern with
your camera's API and keep the plumbing. The protocol is in
[`contracts/driver-protocol.md`](../../../contracts/driver-protocol.md), the
guide in [`docs/drivers.md`](../../../docs/drivers.md).

## Try it

```sh
# A test pattern on rtsp://127.0.0.1:8554/qa (needs ffmpeg)
docker run --rm -d --network host docker.io/bluenviron/mediamtx
# or, with Nix: MTX_PATHS_QA_SOURCE=publisher nix shell nixpkgs#mediamtx -c mediamtx &
ffmpeg -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast \
  -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:8554/qa &

# The driver test kit (from hub/)
cargo run -p camstead-driver-kit -- --host 127.0.0.1 --username admin --password test-pattern \
  --options '{"mainUrl":"rtsp://127.0.0.1:8554/qa"}' -- python3 drivers/sample-python/driver.py

# In the hub
SAMPLE_RTSP_URL=rtsp://127.0.0.1:8554/qa cargo run -p camstead-hub -- --driver drivers/sample-python/driver.py run
```

Then add the camera from the app: discovery shows "Test pattern" at
127.0.0.1 (brand `sample-python`); its password is `test-pattern`.

## Settings

| Variable | Default | Use |
|---|---|---|
| `SAMPLE_CAMERAS` | `127.0.0.1` | Hosts it finds and recognises, comma separated |
| `SAMPLE_PASSWORD` | `test-pattern` | The password its cameras take |
| `SAMPLE_RTSP_URL` | none | The stream when the user gives no `mainUrl` |
| `SAMPLE_EVENT_SECONDS` | `5` | How often motion starts |

## Tests

```sh
python3 -m unittest discover -s hub/drivers/sample-python
```

They run the driver as the hub would and check its answers against
[`contracts/fixtures/driver/`](../../../contracts/fixtures/driver/), the same
files the Rust side checks. `make check` in `hub/` runs them, and runs the
kit against this driver (`camstead-driver-kit/tests/kit.rs`).

## Licence

Apache-2.0 ([`LICENSE`](LICENSE)), unlike the hub around it (MPL-2.0):
copy it into a driver under any licence.
