// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'camera_cache_dao.dart';

// ignore_for_file: type=lint
mixin _$CameraCacheDaoMixin on DatabaseAccessor<AppDatabase> {
  $CachedCamerasTable get cachedCameras => attachedDatabase.cachedCameras;
  CameraCacheDaoManager get managers => CameraCacheDaoManager(this);
}

class CameraCacheDaoManager {
  final _$CameraCacheDaoMixin _db;
  CameraCacheDaoManager(this._db);
  $$CachedCamerasTableTableManager get cachedCameras =>
      $$CachedCamerasTableTableManager(_db.attachedDatabase, _db.cachedCameras);
}
