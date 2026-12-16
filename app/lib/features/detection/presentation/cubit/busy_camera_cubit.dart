import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// A camera with too many events to be useful.
class BusyCamera extends Equatable {
  const BusyCamera({
    required this.id,
    required this.name,
    required this.events,
  });

  final String id;
  final String name;

  /// In the last 24 hours.
  final int events;

  @override
  List<Object?> get props => [id, name, events];
}

/// The quiet row for a busy camera (ADR 0123 §6): the busiest one with 300
/// events or more in 24 hours, or null. Nothing for who can't tune, on a
/// hub without the counts, for 30 days after it's put away, and in the day
/// after tuning (the counts are still from before it).
class BusyCameraCubit extends Cubit<BusyCamera?> {
  BusyCameraCubit(this.hub, this.log, {this.cameraId}) : super(null);

  final HubRepository hub;
  final TuneLog log;

  /// Only this camera (its settings); every camera without it.
  final String? cameraId;

  static const threshold = 300;

  Future<void> load() async {
    if (hub.role != HubRole.owner) return;
    final read = await hub.eventCounts();
    final counts = read.valueOrNull;
    if (isClosed || counts == null) return;
    final now = log.clock.now();
    final busy = [
      for (final c in counts.cameras)
        if (c.total >= threshold &&
            (cameraId == null || c.cameraId == cameraId) &&
            !log.busyHidden(c.cameraId) &&
            !_justTuned(log.tunedAt(c.cameraId), now))
          c,
    ]..sort((a, b) => b.total.compareTo(a.total));
    if (busy.isEmpty) {
      emit(null);
      return;
    }
    final camera = await hub.camera(busy.first.cameraId);
    if (isClosed) return;
    emit(switch (camera.valueOrNull) {
      // One with nothing to tune isn't worth a row.
      final c? when c.capabilities.detectionSettings || c.streams.isNotEmpty =>
        BusyCamera(id: c.id, name: c.name, events: busy.first.total),
      _ => null,
    });
  }

  static bool _justTuned(DateTime? at, DateTime now) =>
      at != null && now.difference(at) < const Duration(days: 1);

  Future<void> dismiss() async {
    final s = state;
    if (s == null) return;
    emit(null);
    await log.hideBusy(s.id);
  }
}
