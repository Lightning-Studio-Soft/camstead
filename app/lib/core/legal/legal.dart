import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// The publisher and copyright holder (the app's code is MPL-2.0). Kept in
/// English on purpose: a legal name isn't copy, and never the contributors.
const legalEntity = 'Lightning Studio LLC';

/// Shown under the version in Settings → About and on the licenses page
/// (first year of publication).
const copyrightNotice = '© 2026 $legalEntity';

/// Licenses of what the app bundles besides pub packages (Flutter lists
/// those itself): the fonts and the icon font, and the picture decoder in
/// the hub inside the app (OpenH264 and jpeg-encoder, ADR 0106). OFL, MIT
/// and BSD require their text to ship with the files. Shown on Settings →
/// About → Licenses.
@visibleForTesting
const bundledLicenseFiles = <String, String>{
  'Inter font': 'assets/fonts/OFL-Inter.txt',
  'Plus Jakarta Sans font': 'assets/fonts/OFL-PlusJakartaSans.txt',
  'Manrope font': 'assets/fonts/OFL-Manrope.txt',
  'Space Grotesk font': 'assets/fonts/OFL-SpaceGrotesk.txt',
  'Phosphor Icons': 'assets/fonts/phosphor/LICENSE-Phosphor.txt',
  'OpenH264': 'assets/licenses/OpenH264.txt',
  'jpeg-encoder': 'assets/licenses/jpeg-encoder.txt',
};

/// Every Rust crate, C library (`libopus`, `aws-lc`, `SQLite`…) and `NOTICE`
/// attribution carried by the hub inside the app (`tool/sync_licenses.dart`).
@visibleForTesting
const hubLicensesAsset = 'assets/licenses/hub-licenses.json';

/// Decodes [hubLicensesAsset] into [LicenseEntry] items.
@visibleForTesting
Iterable<LicenseEntry> parseHubLicenses(String raw) sync* {
  final list = jsonDecode(raw) as List<dynamic>;
  for (final item in list) {
    if (item is! Map<String, dynamic>) continue;
    final pkgs =
        (item['packages'] as List<dynamic>?)?.cast<String>() ?? const [];
    final text = item['text'] as String? ?? '';
    if (pkgs.isNotEmpty && text.isNotEmpty) {
      yield LicenseEntryWithLineBreaks(pkgs, text);
    }
  }
}

/// For `LicenseRegistry.addLicense`.
Stream<LicenseEntry> bundledLicenses() => bundledLicensesFrom(rootBundle);

/// [bundledLicenses] over [bundle] (tests).
@visibleForTesting
Stream<LicenseEntry> bundledLicensesFrom(AssetBundle bundle) async* {
  for (final MapEntry(key: name, value: path) in bundledLicenseFiles.entries) {
    try {
      yield LicenseEntryWithLineBreaks([name], await bundle.loadString(path));
    } on Object {
      // Missing in a bare test bundle.
    }
  }
  try {
    final raw = await bundle.loadString(hubLicensesAsset);
    for (final entry in parseHubLicenses(raw)) {
      yield entry;
    }
  } on Object {
    // Missing in a bare test bundle.
  }
}
