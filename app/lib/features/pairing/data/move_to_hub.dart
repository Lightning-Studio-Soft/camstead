import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/logging/log.dart';

/// A camera that stayed on this phone, and why.
class MoveFailure {
  const MoveFailure({required this.name, required this.failure});

  final String name;

  /// What the new hub answered.
  final AppFailure failure;
}

/// How a move went.
class MoveResult {
  const MoveResult({required this.moved, this.failed = const []});

  final int moved;

  /// The cameras the hub couldn't add: they stay on this phone, and the
  /// phone hub with them.
  final List<MoveFailure> failed;

  bool get complete => failed.isEmpty;
}

/// "Move to a hub" (ADR 0018): the cameras of the hub inside the app go to
/// the hub this phone just paired with, passwords included. Each camera
/// that moved leaves the phone hub, so none stays on both; once all have,
/// the phone hub is erased. The new hub keeps each camera from what the
/// phone hub knew of it, without connecting first: one that's turned off
/// moves too and shows offline there until it's back.
class MoveToHub {
  MoveToHub({required PhoneHub phoneHub, required HubSessions sessions})
    : _phone = phoneHub,
      _sessions = sessions;

  final PhoneHub _phone;
  final HubSessions _sessions;

  /// The phone hub has cameras and the active hub is another one this phone
  /// owns.
  Future<int> camerasToMove() async {
    final phoneId = _phone.hubId;
    final active = _sessions.activeHub;
    if (phoneId == null || active == null || active.id == phoneId) return 0;
    if (active.role != HubRole.owner && active.role != HubRole.admin) return 0;
    try {
      return (await _phone.exportCameras()).length;
    } on Object catch (e) {
      Log.w('phone-hub', 'cameras to move unknown', e);
      return 0;
    }
  }

  Future<MoveResult> move() async {
    final phoneId = _phone.hubId;
    if (phoneId == null) return const MoveResult(moved: 0);
    final cameras = await _phone.exportCameras();
    final hub = _sessions.require;
    final moved = <AddCameraRequest>[];
    final failed = <MoveFailure>[];
    for (final c in cameras) {
      final r = await hub.addCamera(c);
      switch (r) {
        case Ok():
          moved.add(c);
        case Err(:final failure) when failure.code == 'already_added':
          moved.add(c);
        case Err(:final failure):
          Log.w('phone-hub', 'move failed for a camera: ${failure.code}');
          failed.add(MoveFailure(name: c.name ?? c.host, failure: failure));
      }
    }
    if (failed.isEmpty) {
      await _sessions.forget(phoneId);
      await _phone.erase();
    } else {
      await _leavePhone(phoneId, moved);
    }
    return MoveResult(moved: moved.length, failed: failed);
  }

  /// The cameras that moved leave the phone hub; the ones that stayed keep
  /// it running.
  Future<void> _leavePhone(String phoneId, List<AddCameraRequest> moved) =>
      _sessions.withHub(phoneId, (phone) async {
        for (final id in moved.map((c) => c.moved?.id).nonNulls) {
          if (await phone.removeCamera(id) case Err(:final failure)) {
            Log.w('phone-hub', 'a moved camera stayed here: ${failure.code}');
          }
        }
      });
}
