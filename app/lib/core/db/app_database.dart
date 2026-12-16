import 'package:camstead/core/db/daos/camera_cache_dao.dart';
import 'package:camstead/core/db/daos/hubs_dao.dart';
import 'package:camstead/core/db/tables.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:drift/drift.dart';
import 'package:drift/native.dart';
import 'package:drift_flutter/drift_flutter.dart';
import 'package:flutter/foundation.dart';
import 'package:path_provider/path_provider.dart';

part 'app_database.g.dart';

/// Local data: paired hubs and the camera cache. Secrets are not stored
/// here (see `SecretStore`).
@DriftDatabase(
  tables: [PairedHubs, CachedCameras],
  daos: [HubsDao, CameraCacheDao],
)
class AppDatabase extends _$AppDatabase {
  AppDatabase(super.e);

  /// The app's on-disk database: in Documents on phones, where it has
  /// always been, and in the app's support folder on a computer (ADR
  /// 0109), where Documents is the user's own folder and, on Linux
  /// without xdg-user-dirs, doesn't exist.
  factory AppDatabase.open() => AppDatabase(
    driftDatabase(
      name: 'camstead',
      native: PlatformCaps.current.desktop ? desktopOptions : null,
    ),
  );

  /// Where a computer keeps the database.
  @visibleForTesting
  static const desktopOptions = DriftNativeOptions(
    databaseDirectory: getApplicationSupportDirectory,
  );

  /// In-memory database for tests.
  factory AppDatabase.memory() => AppDatabase(NativeDatabase.memory());

  @override
  int get schemaVersion => 2;

  @override
  MigrationStrategy get migration => MigrationStrategy(
    onUpgrade: (m, from, to) async {
      if (from < 2) {
        // Phase 2b: VPN addresses and the helper the hub uses.
        await m.addColumn(pairedHubs, pairedHubs.vpnAddresses);
        await m.addColumn(pairedHubs, pairedHubs.helperUrl);
      }
    },
  );
}
