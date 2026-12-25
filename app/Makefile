# App tasks. Flutter comes from FVM (.fvmrc); `flutter` is not on PATH here.
SHELL := /usr/bin/env bash
# Goldens show clock times: render them in one zone on every machine.
export TZ := America/New_York
FLUTTER_VERSION := $(shell sed -n 's/.*"flutter": "\(.*\)".*/\1/p' .fvmrc)
# FVM's Flutter on the dev machine; CI brings its own Flutter on PATH.
FVM_BIN := $(HOME)/fvm/versions/$(FLUTTER_VERSION)/bin
FLUTTER_BIN := $(if $(wildcard $(FVM_BIN)/flutter),$(FVM_BIN),$(patsubst %/,%,$(dir $(shell command -v flutter 2>/dev/null))))
# The nix dev shell (flake.nix) sets JAVA_HOME and ANDROID_HOME; otherwise
# use the home-directory installs.
ifeq ($(JAVA_HOME),)
ifneq ($(wildcard $(HOME)/.local/share/jdk-21/bin/java),)
export JAVA_HOME := $(HOME)/.local/share/jdk-21
endif
endif
ifeq ($(ANDROID_HOME),)
ifneq ($(wildcard $(HOME)/Android/Sdk),)
export ANDROID_HOME := $(HOME)/Android/Sdk
endif
endif
# The FVM Flutter's dart must win over any system dart (Gradle plugin tasks
# shell out to `dart`).
export PATH := $(FLUTTER_BIN):$(HOME)/.pub-cache/bin:$(if $(JAVA_HOME),$(JAVA_HOME)/bin:)$(if $(ANDROID_HOME),$(ANDROID_HOME)/platform-tools:$(ANDROID_HOME)/emulator:)$(PATH)
FLUTTER := $(if $(FLUTTER_BIN),$(FLUTTER_BIN)/flutter,flutter)
DART := $(if $(FLUTTER_BIN),$(FLUTTER_BIN)/dart,dart)
LOCK := tool/lock.sh
ENV ?= local
DEFINES := --dart-define-from-file=env/$(ENV).json
# First running emulator unless DEVICE is set.
DEVICE ?= $(shell adb devices 2>/dev/null | awk '/^emulator-/{print $$1; exit}')

.PHONY: help env l10n licenses gen themes demo-assets analyze format test test-tools goldens check native apk run e2e-android e2e-remote e2e-push screenshots journeys

help:
	@echo "make check        l10n + codegen + analyze + tests (incl. goldens)"
	@echo "make native       the hub built into the app, for Android (tool/build_native.sh)"
	@echo "make goldens      regenerate golden PNGs (review the diff!)"
	@echo "make themes       regenerate assets/themes from tool/generate_themes.dart (contrast-checked)"
	@echo "make demo-assets  re-render the demo camera pictures (assets/demo)"
	@echo "make run          run on DEVICE (ENV=local)"
	@echo "make e2e-android  integration journeys on the emulator (demo hub)"
	@echo "make journeys     whole-app journeys against a real hub and the local cloud"
	@echo "make screenshots  QA screenshots (SHOT_TARGET, SHOT_THEMES, SHOT_OUT)"
	@echo "make apk          debug APK"

env:
	@for e in local; do [ -f env/$$e.json ] || cp env/$$e.example.json env/$$e.json; done

l10n:
	$(DART) run tool/merge_arb.dart
	$(FLUTTER) gen-l10n

licenses:
	$(DART) run tool/sync_licenses.dart

gen:
	$(DART) run build_runner build

themes:
	$(DART) run tool/generate_themes.dart
	$(DART) format lib/core/theme/builtin_palettes.dart
	$(MAKE) -C ../hub web-assets APP=$(CURDIR) # the hub console uses the same themes

demo-assets:
	$(FLUTTER) test --tags demo-assets test/tool
	tool/render_demo_clips.sh

analyze:
	$(FLUTTER) analyze

format:
	$(DART) format lib test tool integration_test

test:
	$(FLUTTER) test --exclude-tags demo-assets

goldens:
	$(FLUTTER) test --tags golden --update-goldens

# The scripts with tests of their own (no network, no keys).
test-tools:
	bash tool/testflight_upload_test.sh

check: env l10n gen analyze test-tools test

# The hub built into the app ("Phone only", ADR 0018). Phone builds need it;
# desktop tests don't.
native:
	$(LOCK) cargo tool/build_native.sh android

apk: env native
	$(LOCK) gradle $(FLUTTER) build apk --debug $(DEFINES)

run: env native
	$(FLUTTER) run -d $(DEVICE) $(DEFINES)

# One emulator run at a time (tool/lock.sh). Demo hub, no network needed.
e2e-android: env native
	$(LOCK) emulator $(FLUTTER) test integration_test/demo_journey_test.dart -d $(DEVICE) $(DEFINES)

# ENV names a gitignored env/<name>.json containing a fresh PAIR_URI,
# HUB_HOST and RENDEZVOUS_URL. No screenshots or secret logging.
e2e-remote: env
	$(LOCK) emulator $(FLUTTER) test integration_test/remote_hub_test.dart -d $(DEVICE) $(DEFINES)

# Whole-app journeys on this Linux machine, headless: the real app against a
# real hub and the local cloud (docs/qa/USER_FLOWS.md). ONLY='money-*',
# JOBS=2, BUILD=no, JOURNEYS_TARGET=<dir> for the Rust builds.
journeys: env
	FLUTTER=$(FLUTTER) ONLY='$(or $(ONLY),*)' JOBS=$(or $(JOBS),6) BUILD=$(or $(BUILD),yes) tool/journeys.sh

e2e-push: env
	$(LOCK) emulator $(FLUTTER) test integration_test/push_test.dart -d $(DEVICE) $(DEFINES)

# QA screenshots: every main screen in each of SHOT_THEMES, captured from the
# device (adb screencap) into SHOT_OUT.
SHOT_THEMES ?= lagoon,lagoon_night,sunrise
SHOT_OUT ?= build/shots
# integration_test/history_shots_test.dart: History and the clip player.
SHOT_TARGET ?= integration_test/screenshots_test.dart
screenshots: env
	$(LOCK) emulator tool/capture_shots.sh $(DEVICE) $(SHOT_OUT) $(SHOT_TARGET) \
	  $(DEFINES) --dart-define=SHOT_THEMES=$(SHOT_THEMES)
