import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';

/// Rename, group and remove cameras (owners and admins): what the cameras
/// list, a camera's settings and Settings → Cameras all do, in one place.
///
/// Groups are the hub's (ADR 0009): a camera can be in several, and a group
/// shared with someone shares its cameras.
class CameraOrganizer {
  const CameraOrganizer(this._hub);
  final HubRepository _hub;

  Future<Result<Camera>> rename(String cameraId, String name) =>
      _hub.renameCamera(cameraId, name.trim());

  Future<Result<void>> remove(String cameraId) => _hub.removeCamera(cameraId);

  Future<Result<Group>> createGroup(
    String name, {
    List<String> cameraIds = const [],
  }) => _hub.createGroup(GroupRequest(name: name.trim(), cameraIds: cameraIds));

  Future<Result<Group>> renameGroup(Group group, String name) =>
      _hub.updateGroup(
        group.id,
        GroupRequest(name: name.trim(), cameraIds: group.cameraIds),
      );

  Future<Result<void>> deleteGroup(String groupId) => _hub.deleteGroup(groupId);

  /// Puts [cameraId] in exactly [groupIds]: added to those it isn't in,
  /// taken out of the others. Stops at the first failure.
  Future<Result<void>> setGroups(
    String cameraId,
    Set<String> groupIds,
    List<Group> groups,
  ) async {
    for (final g in groups) {
      final isIn = g.cameraIds.contains(cameraId);
      if (isIn == groupIds.contains(g.id)) continue;
      final r = await _hub.updateGroup(
        g.id,
        GroupRequest(
          name: g.name,
          cameraIds: isIn
              ? [
                  for (final c in g.cameraIds)
                    if (c != cameraId) c,
                ]
              : [...g.cameraIds, cameraId],
        ),
      );
      if (r case Err(:final failure)) return Err(failure);
    }
    return const Ok<void>(null);
  }
}

/// The groups [cameraId] is in.
Set<String> groupsOf(String cameraId, List<Group> groups) => {
  for (final g in groups)
    if (g.cameraIds.contains(cameraId)) g.id,
};
