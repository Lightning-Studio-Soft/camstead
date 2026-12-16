import 'dart:convert';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:flutter/services.dart';

/// Loads the bundled themes (`assets/themes/<id>.json`) in the order of
/// `assets/themes/index.json`. A malformed file is skipped with a log line;
/// the compiled-in Lagoon pair always exists.
class ThemeRepository {
  ThemeRepository({AssetBundle? bundle}) : _bundle = bundle ?? rootBundle;

  final AssetBundle _bundle;

  static const indexAsset = 'assets/themes/index.json';

  Future<List<ThemeSpec>> loadBundled() async {
    final byId = <String, ThemeSpec>{
      BuiltinPalettes.lagoon.id: BuiltinPalettes.lagoon,
      BuiltinPalettes.lagoonNight.id: BuiltinPalettes.lagoonNight,
    };
    var order = <String>[];
    try {
      final index = jsonDecode(
        await _bundle.loadString(indexAsset),
      ) as Map<String, dynamic>;
      order = (index['themes'] as List)
          .map((t) => (t as Map)['id'] as String)
          .toList();
    } on Object catch (e) {
      Log.w('theme', 'no theme index', e);
    }
    for (final id in order) {
      final path = 'assets/themes/$id.json';
      try {
        final json = jsonDecode(await _bundle.loadString(path));
        if (json is! Map<String, dynamic>) continue;
        final spec = ThemeSpec.fromJson(json);
        byId[spec.id] = spec;
      } on Object catch (e) {
        Log.w('theme', 'skipping $path', e);
      }
    }
    int rank(String id) {
      final i = order.indexOf(id);
      return i < 0 ? order.length : i;
    }

    return byId.values.toList()
      ..sort((a, b) => rank(a.id).compareTo(rank(b.id)));
  }
}
