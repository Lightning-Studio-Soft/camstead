import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/theme/theme_repository.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/history/data/clip_thumbs.dart';
import 'package:get_it/get_it.dart';

/// Every bundled theme, read from disk (gallery order).
List<ThemeSpec> bundledThemes() {
  final index =
      jsonDecode(File('assets/themes/index.json').readAsStringSync()) as Map;
  return [
    for (final t in index['themes'] as List)
      ThemeSpec.fromJson(
        (jsonDecode(
          File('assets/themes/${(t as Map)['id']}.json').readAsStringSync(),
        ) as Map).cast<String, dynamic>(),
      ),
  ];
}

class DiskThemes extends ThemeRepository {
  @override
  Future<List<ThemeSpec>> loadBundled() async => bundledThemes();
}

/// A loaded ThemeCubit with [appearance] (outside the fake-async zone).
Future<ThemeCubit> themeCubit(
  LocalPrefs prefs, [
  Appearance appearance = const Appearance(),
]) async {
  final c = ThemeCubit(repository: DiskThemes(), prefs: prefs);
  await c.load();
  await c.update((_) => appearance);
  return c;
}

/// Fills the event picture cache so tiles show pictures in the first frame.
Future<void> warmEventThumbs(HubRepository hub, {int count = 20}) async {
  final thumbs = GetIt.I<EventThumbs>();
  for (final e in DemoHub.events(
    DateTime.utc(2026, 10, 4, 20, 20),
  ).take(count)) {
    if (e.hasSnapshot) await thumbs.load(hub, e.id);
  }
}

/// Fills the clip thumbnail cache so cards show pictures in the first frame.
Future<void> warmClipThumbs(HubRepository hub, Iterable<HubClip> clips) async {
  final thumbs = GetIt.I<ClipThumbs>();
  for (final c in clips) {
    await thumbs.load(hub, c.id);
  }
}
