#!/usr/bin/env bash
# Presses the strip beside an iPhone Duo's camera as a finger would, with
# XCTest, in demo mode on a booted Duo simulator, and takes pictures. On the
# Mac, from app/, with a simulator build of tool/duo_strip/main.dart installed
# (the app, told by the tests to lie on its side; its measures go to
# measured.txt in the out folder):
#
#   flutter build ios --simulator --debug -t tool/duo_strip/main.dart \
#     --dart-define-from-file=env/local.json --dart-define=DUO_DIR=<out folder>
#   tool/duo_strip/run.sh <simulator udid> <out folder> [label] [only-test…]
#
# Dark and large text are the simulator's:
#   xcrun simctl ui <udid> appearance dark
#   xcrun simctl ui <udid> content_size accessibility-extra-large
# CASE_EDGE=5 before it: iOS's "Shift Left Edge" (a case over the closed phone's
# left edge), as a real one has it: a screen 5 points narrower. Upright only.
# Pictures and result.txt go to the out folder.
set -euo pipefail
U="${1:?simulator udid}"; OUT="${2:?out folder}"; LABEL="${3:-light}"; shift $(( $# < 3 ? $# : 3 ))
HERE="$(cd "$(dirname "$0")" && pwd)"; W="$OUT/project"
mkdir -p "$OUT" "$W"
cp "$HERE/StripTests.swift" "$W/"
{ echo 'let symbolNames = ['
  grep -oE "'[a-z0-9.]+'," lib/core/design/side_strip/side_strip_symbols.dart | tr "'" '"' | sort -u
  echo ']'; } > "$W/Symbols.swift"
GEMS=$(ls -d /opt/homebrew/Cellar/cocoapods/*/libexec | tail -1)
GEM_HOME="$GEMS" /opt/homebrew/opt/ruby/bin/ruby - "$W" <<'R'
require 'xcodeproj'
dir = ARGV[0]
project = Xcodeproj::Project.new("#{dir}/Strip.xcodeproj")
target = project.new_target(:ui_test_bundle, 'StripTests', :ios, '27.0')
%w[StripTests.swift Symbols.swift].each { |f| target.add_file_references([project.new_file("#{dir}/#{f}")]) }
target.build_configurations.each do |c|
  c.build_settings.merge!('PRODUCT_BUNDLE_IDENTIFIER' => 'com.mycamstead.striptests', 'SWIFT_VERSION' => '5.0',
    'GENERATE_INFOPLIST_FILE' => 'YES', 'CODE_SIGNING_ALLOWED' => 'NO', 'USES_XCTRUNNER' => 'YES',
    'TARGETED_DEVICE_FAMILY' => '1,2')
end
project.save
scheme = Xcodeproj::XCScheme.new
scheme.add_test_target(target)
scheme.save_as(project.path, 'Strip')
R
ONLY=(); for t in "$@"; do ONLY+=("-only-testing:StripTests/StripTests/$t"); done
[ -z "${CASE_EDGE:-}" ] || export TEST_RUNNER_CASE_EDGE="$CASE_EDGE"
TEST_RUNNER_OUT="$OUT" TEST_RUNNER_LABEL="$LABEL" xcodebuild test -project "$W/Strip.xcodeproj" \
  -scheme Strip -destination "id=$U" -derivedDataPath "$W/derived" -resultBundlePath "$W/$LABEL-$(date +%s).xcresult" \
  ${ONLY[@]+"${ONLY[@]}"} > "$OUT/$LABEL.txt" 2>&1 < /dev/null || true
grep -E "STRIP |error:|Test Case.*(passed|failed)|TEST (SUCCEEDED|FAILED)|Executed" "$OUT/$LABEL.txt" | sort -u | cut -c1-900
