import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/db/tables.dart';
import 'package:drift/drift.dart';

part 'camera_cache_dao.g.dart';

/// The last camera list per hub (cameras feature).
@DriftAccessor(tables: [CachedCameras])
class CameraCacheDao extends DatabaseAccessor<AppDatabase>
    with _$CameraCacheDaoMixin {
  CameraCacheDao(super.attachedDatabase);

  /// Camera JSON strings for [hubId], in grid order.
  Future<List<String>> read(String hubId) async {
    final rows =
        await (select(cachedCameras)
              ..where((c) => c.hubId.equals(hubId))
              ..orderBy([(c) => OrderingTerm(expression: c.position)]))
            .get();
    return [for (final r in rows) r.json];
  }

  /// Replaces [hubId]'s cache with [json] (camera id → JSON, in order).
  Future<void> replace(
    String hubId,
    List<(String id, String json)> json,
    DateTime now,
  ) => transaction(() async {
    await (delete(cachedCameras)..where((c) => c.hubId.equals(hubId))).go();
    await batch((b) {
      b.insertAll(cachedCameras, [
        for (var i = 0; i < json.length; i++)
          CachedCamerasCompanion.insert(
            hubId: hubId,
            id: json[i].$1,
            position: i,
            json: json[i].$2,
            updatedAt: now,
          ),
      ]);
    });
  });

  Future<void> clear(String hubId) =>
      (delete(cachedCameras)..where((c) => c.hubId.equals(hubId))).go();
}
