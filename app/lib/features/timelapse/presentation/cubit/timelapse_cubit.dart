import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum TimelapseEffect { failed }

class TimelapseState extends Equatable {
  const TimelapseState({
    this.loading = true,
    this.saving = false,
    this.starting = false,
    this.timelapse,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final bool saving;

  /// Start or Stop is on its way.
  final bool starting;
  final Timelapse? timelapse;
  final AppFailure? failure;
  final TimelapseEffect? effect;
  final int effectId;

  TimelapseSettings? get settings => timelapse?.settings;
  bool get running => timelapse?.running != null;

  TimelapseState copyWith({
    bool? loading,
    bool? saving,
    bool? starting,
    Timelapse? timelapse,
    AppFailure? failure,
    bool clearFailure = false,
    TimelapseEffect? effect,
  }) => TimelapseState(
    loading: loading ?? this.loading,
    saving: saving ?? this.saving,
    starting: starting ?? this.starting,
    timelapse: timelapse ?? this.timelapse,
    failure: clearFailure ? null : (failure ?? this.failure),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    saving,
    starting,
    timelapse,
    failure,
    effect,
    effectId,
  ];
}

/// Camera settings → Time lapse (ADR 0039): its settings, saved at once (a
/// refused change comes back as it was), and Start / Stop. While one runs,
/// it's read again every [refreshEvery] (null: never), so its frames and
/// whether it's capturing stay current: the hub sends no update per frame.
class TimelapseCubit extends Cubit<TimelapseState> {
  TimelapseCubit(
    HubRepository hub, {
    required this.cameraId,
    required LocalTimeZone timeZone,
    this.refreshEvery,
  }) : _hub = hub,
       _timeZone = timeZone,
       super(const TimelapseState());

  /// What the screen uses (the module passes it; tests opt in).
  static const whileRunning = Duration(seconds: 5);

  final HubRepository _hub;
  final LocalTimeZone _timeZone;
  final String cameraId;
  final Duration? refreshEvery;
  var _generation = 0;

  /// Bumped by every read and write but the refresh's own, so a refresh
  /// still on its way never overwrites what came after it.
  var _epoch = 0;
  Timer? _refresh;

  Future<void> load() async {
    _epoch++;
    final r = await _hub.timelapse(cameraId);
    if (isClosed) return;
    emit(
      r.when(
        ok: (v) =>
            state.copyWith(loading: false, timelapse: v, clearFailure: true),
        err: (f) => state.copyWith(loading: false, failure: f),
      ),
    );
    _follow();
  }

  /// Refreshes while one runs; stops once none does.
  void _follow() {
    final every = refreshEvery;
    if (every == null || isClosed || !state.running) {
      _refresh?.cancel();
      _refresh = null;
      return;
    }
    _refresh ??= Timer.periodic(every, (_) => unawaited(_refreshNow()));
  }

  Future<void> _refreshNow() async {
    if (state.saving || state.starting) return;
    final epoch = _epoch;
    final r = await _hub.timelapse(cameraId);
    if (isClosed || epoch != _epoch || state.saving || state.starting) return;
    if (r.valueOrNull case final value?) {
      emit(state.copyWith(timelapse: value));
      _follow();
    }
  }

  @override
  Future<void> close() {
    _refresh?.cancel();
    return super.close();
  }

  Future<void> setInterval(int seconds) =>
      _change((s) => s.copyWith(intervalSeconds: seconds));

  Future<void> setSpan(int minutes) => _change(
    (s) => s.copyWith(spanMinutes: minutes),
    // A daily one lasts a day at most: a longer span ends the daily time.
    clearDaily: minutes > TimelapseSettings.maxDailySpan,
  );

  Future<void> setFps(int fps) => _change((s) => s.copyWith(fps: fps));

  Future<void> setStream(StreamKind stream) {
    final t = state.timelapse;
    if (t == null || (stream == StreamKind.main && !t.canHd)) {
      return Future.value();
    }
    return _change((s) => s.copyWith(stream: stream));
  }

  /// Every day at 06:00 in this phone's zone, or by hand only.
  Future<void> setDaily({required bool on}) async {
    final s = state.settings;
    if (s == null || (s.daily != null) == on) return;
    if (!on) {
      await _change((s) => s, clearDaily: true);
      return;
    }
    final zone = await _timeZone.name();
    if (isClosed) return;
    await _change(
      (s) => s.copyWith(
        daily: DailyStart(start: '06:00', timeZone: zone),
        spanMinutes: s.spanMinutes > TimelapseSettings.maxDailySpan
            ? TimelapseSettings.maxDailySpan
            : null,
      ),
    );
  }

  Future<void> setDailyStart(String hm) {
    final daily = state.settings?.daily;
    if (daily == null) return Future.value();
    return _change((s) => s.copyWith(daily: daily.copyWith(start: hm)));
  }

  Future<void> _change(
    TimelapseSettings Function(TimelapseSettings s) f, {
    bool clearDaily = false,
  }) async {
    final before = state.timelapse;
    if (before == null) return;
    var next = f(before.settings);
    if (clearDaily) next = next.copyWith(clearDaily: true);
    if (next == before.settings) return;
    final gen = ++_generation;
    _epoch++;
    emit(
      state.copyWith(saving: true, timelapse: before.copyWith(settings: next)),
    );
    final r = await _hub.setTimelapse(cameraId, next);
    if (isClosed || gen != _generation) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(saving: false, timelapse: value));
        _follow();
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            timelapse: before,
            failure: failure,
            effect: TimelapseEffect.failed,
          ),
        );
    }
  }

  Future<void> start() => _run(() => _hub.startTimelapse(cameraId));

  Future<void> stop() => _run(() => _hub.stopTimelapse(cameraId));

  Future<void> _run(Future<Result<Timelapse>> Function() call) async {
    if (state.starting || state.timelapse == null) return;
    emit(state.copyWith(starting: true));
    _epoch++;
    final r = await call();
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(starting: false, timelapse: value));
        _follow();
      case Err(:final failure):
        emit(
          state.copyWith(
            starting: false,
            failure: failure,
            effect: TimelapseEffect.failed,
          ),
        );
        // A lost answer may still have started or stopped it.
        await load();
    }
  }
}
