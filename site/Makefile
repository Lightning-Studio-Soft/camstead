# Camstead website (mycamstead.com). Run in the flake's site shell:
#   nix develop ..#site -c make <target>
#
#   make media     pictures and fonts from committed sources (scripts/media.sh)
#   make build     dist/ (needs media)
#   make dev       local server with live reload
#   make preview   serve dist/ on http://localhost:4173
#   make shots     QA screenshots of every page into $(SHOTS) (PAGES="plus terms": only those)
#   make deploy    upload dist/ to the site bucket and refresh CloudFront (cloud/infra/site)

SHELL := /usr/bin/env bash
AWS_PROFILE ?=
AWS_ENV := $(if $(AWS_PROFILE),AWS_PROFILE=$(AWS_PROFILE))
SHOTS ?= ../docs/qa/$(shell date +%F)-website

.PHONY: install media build dev preview shots deploy

node_modules: package.json
	pnpm install --frozen-lockfile || pnpm install
	@touch node_modules

install: node_modules

media:
	scripts/media.sh

build: node_modules
	pnpm build

dev: node_modules
	pnpm dev

preview: build
	pnpm preview

shots: build
	scripts/shots.sh $(SHOTS)

deploy: build
	@if [ -z "$(AWS_PROFILE)" ] && [ -z "$$AWS_ACCESS_KEY_ID" ] && [ -z "$$AWS_WEB_IDENTITY_TOKEN_FILE" ]; then \
	  echo "Refusing: pass AWS_PROFILE=<profile> (or run where a role's credentials are set)"; exit 1; fi
	$(AWS_ENV) scripts/deploy.sh
