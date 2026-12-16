# Camstead hub. Toolchain pinned in rust-toolchain.toml.
.PHONY: check deny fmt clippy test run pair info release soak web-assets demo

DATA ?= .data
DEV_HTTP ?= 127.0.0.1:8181

check: ## fmt check + clippy (deny warnings) + all tests, the Python sample driver's too
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo test --workspace
	@if command -v python3 >/dev/null; then python3 -m unittest discover -s drivers/sample-python; \
	else echo "python3 not found: the Python sample driver's tests were skipped"; fi

# The licence gate (deny.toml): every dependency must fit the hub's MPL-2.0 (cargo-deny, in the flake's rust shell).
deny: ## cargo deny check licenses
	cargo deny check licenses

fmt:
	cargo fmt --all

test:
	cargo test --workspace

run: ## run the hub with the loopback dev page (http://$(DEV_HTTP))
	cargo run -p camstead-hub -- --data-dir $(DATA) --dev-http $(DEV_HTTP) run

pair: ## print a new pairing link + QR (works while the hub runs)
	cargo run -q -p camstead-hub -- --data-dir $(DATA) pair

info:
	cargo run -q -p camstead-hub -- --data-dir $(DATA) info

release: ## optimized binary in target/release/camstead-hub
	cargo build --release -p camstead-hub

# Hardware check against a Reolink camera: CAM=<address>, the login in
# CAM_USER (default admin) and CAM_PASS, or in ~/.config/camstead/cam.env
# (CAM_USER=…, CAM_PASS=…), which wins when it's there.
CAM ?=
probe:
	@test -n "$(CAM)" || { echo "set CAM=<the camera address>"; exit 2; }
	set -a; [ -f ~/.config/camstead/cam.env ] && . ~/.config/camstead/cam.env; set +a; cargo run -q -p camstead-reolink --example cam_probe -- $(CAM)

# The hub console (dev page) uses the app's themes and fonts, and `make demo`
# the app's demo pictures. The Docker build only sees hub/, so they are
# copied here; a test fails when they drift while the app is next to the
# hub. APP: the app's folder (default ../app).
WEB := crates/camstead-hub/web
DEMO := crates/camstead-hub/examples/demo
APP ?= ../app
web-assets: ## copy the app's themes, fonts and demo pictures into the hub console
	@test -d $(APP)/assets || { echo "no app at $(APP): set APP=<path to the app folder>"; exit 1; }
	rm -f $(WEB)/themes/*.json $(WEB)/fonts/*
	mkdir -p $(WEB)/themes $(WEB)/fonts
	cp $(APP)/assets/themes/*.json $(WEB)/themes/
	cp $(APP)/assets/fonts/*.ttf $(APP)/assets/fonts/OFL-*.txt $(WEB)/fonts/
	for f in $(DEMO)/*.png; do cp $(APP)/assets/demo/$$(basename $$f) $$f; done

demo: ## the console with demo cameras and no real camera (http://127.0.0.1:8182)
	cargo run -p camstead-hub --example dev_demo
