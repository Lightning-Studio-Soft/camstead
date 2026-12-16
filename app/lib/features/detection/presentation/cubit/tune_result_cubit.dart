import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// A camera's events in the day before it was tuned and in the last day.
class TuneResult extends Equatable {
  const TuneResult({required this.before, required this.after});

  final int before;
  final int after;

  @override
  List<Object?> get props => [before, after];
}

/// Before and after tuning (ADR 0123 §6), counted by the hub: from a day
/// after it, for two weeks. Null otherwise, and on an older hub.
class TuneResultCubit extends Cubit<TuneResult?> {
  TuneResultCubit(this.hub, this.cameraId, this.log) : super(null);

  final HubRepository hub;
  final String cameraId;
  final TuneLog log;

  static const _day = Duration(days: 1);
  static const shownFor = Duration(days: 14);

  Future<void> load() async {
    final at = log.tunedAt(cameraId);
    final age = at == null ? null : log.clock.now().difference(at);
    if (age == null || age < _day || age > shownFor) {
      emit(null);
      return;
    }
    final (before, after) = await (
      hub.eventCounts(since: at!.subtract(_day), until: at),
      hub.eventCounts(),
    ).wait;
    if (isClosed) return;
    final b = before.valueOrNull?.of(cameraId)?.total;
    final a = after.valueOrNull?.of(cameraId)?.total;
    emit(b == null || a == null ? null : TuneResult(before: b, after: a));
  }
}
