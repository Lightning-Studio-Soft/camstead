import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/app_info/app_info.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/history/data/clip_thumbs.dart';
import 'package:clock/clock.dart';
import 'package:flutter/services.dart';
import 'package:get_it/get_it.dart';

/// "Now" in every test: 2026-10-04 20:20 UTC.
final testNow = DateTime.utc(2026, 10, 4, 20, 20);
final testClock = Clock.fixed(testNow);

/// Reads a bundled asset straight from disk (no asset bundle in the
/// fake-async zone).
Uint8List assetBytes(String path) => File(path).readAsBytesSync();

/// An asset bundle that reads from disk synchronously-ish (for repositories
/// under fake async).
class DiskBundle extends CachingAssetBundle {
  @override
  Future<ByteData> load(String key) async =>
      ByteData.sublistView(File(key).readAsBytesSync());
}

/// The demo hub on disk assets and the fixed clock.
FakeHubRepository fakeHub({HubRole role = HubRole.owner}) =>
    FakeHubRepository(clock: testClock, bundle: DiskBundle(), role: role);

/// What screens resolve from GetIt directly (clock, thumbnails, sharer,
/// sessions). Call in setUp; `GetIt.I.reset` in tearDown. [openHub] gives a
/// paired hub its repository (the demo hub by default).
Future<void> registerScreenDeps({
  LocalPrefs? prefs,
  HubRepository Function(PairedHub hub)? openHub,
}) async {
  final g = GetIt.I;
  final p = prefs ?? await LocalPrefs.open();
  final secrets = MemorySecretStore();
  final db = AppDatabase.memory();
  g
    ..registerSingleton<AppDatabase>(db, dispose: (d) => d.close())
    ..registerSingleton<Env>(Env.test())
    ..registerSingleton<PhoneHub>(const UnavailablePhoneHub())
    ..registerSingleton<AppClock>(AppClock(testClock))
    ..registerSingleton<AppInfo>(const AppInfo(version: '0.1.0', build: '1'))
    ..registerSingleton<EventThumbs>(EventThumbs())
    ..registerSingleton<ClipThumbs>(ClipThumbs())
    ..registerSingleton<Sharer>(RecordingSharer())
    ..registerSingleton<GallerySaver>(RecordingGallerySaver())
    ..registerSingleton<LocalPrefs>(p)
    ..registerSingleton<HubSessions>(
      HubSessions(
        store: HubStore(dao: db.hubsDao, secrets: secrets),
        prefs: p,
        open: (
          hub,
          token, {
          required onAddressChanged,
          required onUnauthorized,
          required onReachChanged,
        }) => openHub?.call(hub) ?? fakeHub(),
        openDemo: fakeHub,
      ),
    )
    ..registerSingleton<PresenceReporter>(
      PresenceReporter(sessions: g<HubSessions>(), prefs: p),
    );
}
