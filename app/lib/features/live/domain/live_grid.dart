import 'dart:math' as math;
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/widgets.dart';

/// What one tile of the live grid shows (ADR 0047).
enum TileStatus {
  /// Next in line: the grid starts a few sessions at a time.
  waiting,
  connecting,

  /// The first frame is on screen.
  live,

  /// The camera is offline, or its sessions failed: nothing to retry now.
  offline,

  /// The camera sleeps: no video, never its old picture.
  privacy,

  /// This phone may not watch it (live view off, out of its cameras or
  /// hours).
  notAllowed,

  /// It didn't play after its retries: the full view has Retry.
  noVideo,

  /// The home's relay allowance is used up (ADR 0015).
  relayLimit,

  /// Held until "Play all": away over a metered relay, only the first
  /// tile plays by itself.
  held;

  /// Says something over the picture (not connecting or live).
  bool get calm => switch (this) {
    waiting || connecting || live => false,
    _ => true,
  };
}

class LiveTile extends Equatable {
  const LiveTile({
    required this.camera,
    this.status = TileStatus.waiting,
    this.view,
    this.picture,
    this.failure,
    this.attempts = 0,
  });

  final Camera camera;
  final TileStatus status;

  /// The session on screen (connecting or live).
  final LiveConnection? view;

  /// The last picture, under the video until its first frame.
  final Uint8List? picture;
  final AppFailure? failure;

  /// Sessions tried since it last played.
  final int attempts;

  String get id => camera.id;

  LiveTile copyWith({
    Camera? camera,
    TileStatus? status,
    LiveConnection? view,
    bool clearView = false,
    Uint8List? picture,
    bool clearPicture = false,
    AppFailure? failure,
    bool clearFailure = false,
    int? attempts,
  }) => LiveTile(
    camera: camera ?? this.camera,
    status: status ?? this.status,
    view: clearView ? null : (view ?? this.view),
    picture: clearPicture ? null : (picture ?? this.picture),
    failure: clearFailure ? null : (failure ?? this.failure),
    attempts: attempts ?? this.attempts,
  );

  @override
  List<Object?> get props => [
    camera,
    status,
    view,
    // A new picture is a new list; comparing bytes would be slow.
    if (picture case final p?) identityHashCode(p),
    failure,
    attempts,
  ];
}

/// How many tiles a screen gets: 2 × 2 on a phone, 3 × 3 on a tablet.
abstract final class LiveGridLayout {
  /// From this shortest side a screen is a tablet.
  static const double tabletSide = 600;

  static int columnsFor(Size size) => size.shortestSide >= tabletSide ? 3 : 2;

  static int maxTilesFor(Size size) => math.pow(columnsFor(size), 2).toInt();

  /// The tile width that fits [count] tiles of [aspect] in [box] with
  /// [gap] between them, [columns] across.
  static double tileWidth({
    required Size box,
    required int count,
    required int columns,
    required double gap,
    double aspect = 16 / 9,
  }) {
    final rows = math.max(1, (count / columns).ceil());
    final byWidth = (box.width - gap * (columns - 1)) / columns;
    final byHeight = (box.height - gap * (rows - 1)) / rows * aspect;
    return math.max(0, math.min(byWidth, byHeight));
  }
}
