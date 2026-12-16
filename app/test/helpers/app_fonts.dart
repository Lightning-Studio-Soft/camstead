import 'dart:convert';

import 'package:flutter/services.dart';

/// The app's bundled fonts and icons, for a widget test that measures or
/// draws real text. Outside the fake-async zone (`tester.runAsync`).
Future<void> loadAppFonts() async {
  final manifest =
      jsonDecode(await rootBundle.loadString('FontManifest.json')) as List;
  for (final family in manifest.cast<Map<String, dynamic>>()) {
    final loader = FontLoader(family['family'] as String);
    for (final font in (family['fonts'] as List).cast<Map<String, dynamic>>()) {
      loader.addFont(rootBundle.load(font['asset'] as String));
    }
    await loader.load();
  }
}
