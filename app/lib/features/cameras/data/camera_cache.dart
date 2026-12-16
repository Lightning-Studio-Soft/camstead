import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/db/daos/camera_cache_dao.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:clock/clock.dart';

/// The last camera list per hub, so the grid shows at once on launch and
/// stays useful when the hub is out of reach.
abstract interface class CameraCache {
  Future<List<Camera>> read(String hubId);
  Future<void> write(String hubId, List<Camera> cameras);
}

class DriftCameraCache implements CameraCache {
  DriftCameraCache({required CameraCacheDao dao, required Clock clock})
    : _dao = dao,
      _clock = clock;

  final CameraCacheDao _dao;
  final Clock _clock;

  @override
  Future<List<Camera>> read(String hubId) async {
    try {
      return [
        for (final j in await _dao.read(hubId))
          Camera.fromJson(asJson(jsonDecode(j))),
      ];
    } on Object catch (e) {
      Log.w('cameras', 'cache unreadable', e);
      return const [];
    }
  }

  @override
  Future<void> write(String hubId, List<Camera> cameras) => _dao.replace(
    hubId,
    [for (final c in cameras) (c.id, jsonEncode(c.toJson()))],
    _clock.now(),
  );
}

class MemoryCameraCache implements CameraCache {
  final Map<String, List<Camera>> byHub = {};

  @override
  Future<List<Camera>> read(String hubId) async => byHub[hubId] ?? const [];

  @override
  Future<void> write(String hubId, List<Camera> cameras) async =>
      byHub[hubId] = cameras;
}
