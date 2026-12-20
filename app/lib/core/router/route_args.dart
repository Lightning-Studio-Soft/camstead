import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';

/// What the camera view gets from the grid: the camera and its latest
/// picture, so the hero flight and the placeholder are seamless.
class CameraViewArgs {
  const CameraViewArgs({required this.camera, this.snapshot});
  final Camera camera;
  final Uint8List? snapshot;
}

/// What the event detail route gets: the event (there is no single-event
/// endpoint) and which picture it flies from.
class EventRouteArgs {
  const EventRouteArgs({
    required this.event,
    this.heroScope = 'list',
    this.cameraName = '',
  });
  final HubEvent event;
  final String heroScope;

  /// The camera's name as the alert said it, shown until the hub answers.
  final String cameraName;
}

/// What the live grid gets from the cameras tab: the latest pictures, shown
/// until each tile plays (ADR 0047).
class LiveGridRouteArgs {
  const LiveGridRouteArgs({this.pictures = const {}});
  final Map<String, Uint8List> pictures;
}

/// Hero tag shared by a camera's tile and its live view.
String cameraHeroTag(String cameraId) => 'camera.$cameraId';

/// Hero tag for an event's picture, per place it's shown ([scope]).
String eventHeroTag(String eventId, [String scope = 'list']) =>
    'event.$scope.$eventId';

/// What the clip player gets from History: the clip as listed (the player
/// refreshes it from `GET /v1/clips/{id}/meta`).
class ClipRouteArgs {
  const ClipRouteArgs({required this.clip, this.cameraName});
  final HubClip clip;
  final String? cameraName;
}
