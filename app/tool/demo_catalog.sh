#!/usr/bin/env bash
# The demo hub's copy of the brand catalog (ADR 0052), from the hub's own:
#   nix develop .#rust -c app/tool/demo_catalog.sh
# writes app/lib/core/hub/demo_catalog.dart. camstead-presets' tests fail
# while the copy differs from `catalog.json`'s wire form.
set -euo pipefail
ROOT=$(git rev-parse --show-toplevel)
OUT=$ROOT/app/lib/core/hub/demo_catalog.dart
WIRE=$(cd "$ROOT/hub" && cargo run -q -p camstead-presets --example catalog_wire)
# A raw Dart string (r''' … '''): $ and backslashes stay as they are;
# only three quotes in a row would end it.
case $WIRE in
  *"'''"*) echo "the catalog has three quotes in a row: Dart's raw string can't hold them" >&2; exit 1 ;;
esac
{
  cat <<'HEAD'
import 'dart:convert';

import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/json.dart';

/// The demo hub's brand catalog: a copy of what a hub answers to
/// `GET /v1/catalog` (ADR 0052), written by `app/tool/demo_catalog.sh`
/// and checked against the hub's own by `camstead-presets`' tests. Run
/// it again after `catalog.json` changes.
CatalogResponse demoCatalog() =>
    CatalogResponse.fromJson(asJson(jsonDecode(_demoCatalog)));

const _demoCatalog = r'''
{"brands":[
HEAD
  printf '%s' "$WIRE" | jq -c '.brands[]' | sed '$!s/$/,/'
  printf "]}\n''';\n"
} > "$OUT"
echo "wrote $OUT"
