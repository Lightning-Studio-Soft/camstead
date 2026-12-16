import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class CloudClipsState extends Equatable {
  const CloudClipsState({
    this.loading = true,
    this.days = const [],
    this.day,
    this.loadingDay = false,
    this.clips = const [],
    this.hour,
    this.selected,
    this.source,
    this.progress,
    this.failure,
  });

  /// More clips than this in a day (24/7 segments): one hour at a time.
  static const byHourAbove = 60;

  final bool loading;

  /// Days with cloud clips, newest first (local midnight).
  final List<DateTime> days;
  final DateTime? day;
  final bool loadingDay;

  /// The day's clips, newest first.
  final List<CloudClip> clips;

  /// The local hour shown when the day is long ([byHourAbove]).
  final int? hour;
  final CloudClip? selected;

  /// The selected clip, ready to play.
  final ClipSource? source;

  /// 0–1 while the selected clip downloads.
  final double? progress;
  final AppFailure? failure;

  /// The hub has no way into the bucket now.
  bool get unavailable => failure?.code == RecordingErrors.cloudUnavailable;

  /// The selected clip was sealed with a key the hub inside the app doesn't
  /// have (ADR 0035): the recovery code or a key file brings it.
  bool get needsKey => failure?.code == RecordingErrors.needsKey;

  /// The key id [needsKey] names, when the hub said.
  String? get neededKeyId => switch (failure?.detail) {
    NeedsKey(:final keyId) => keyId,
    _ => null,
  };

  bool get byHour => clips.length > byHourAbove;

  /// Local hours with clips, newest first.
  List<int> get hours =>
      {for (final c in clips) c.startedAt.toLocal().hour}.toList()
        ..sort((a, b) => b.compareTo(a));

  /// The clips listed: the whole day, or the chosen hour of a long one.
  List<CloudClip> get shown => byHour && hour != null
      ? clips.where((c) => c.startedAt.toLocal().hour == hour).toList()
      : clips;

  CloudClipsState copyWith({
    bool? loading,
    List<DateTime>? days,
    DateTime? day,
    bool? loadingDay,
    List<CloudClip>? clips,
    int? hour,
    bool clearHour = false,
    CloudClip? selected,
    bool clearSelected = false,
    ClipSource? source,
    bool clearSource = false,
    double? progress,
    bool clearProgress = false,
    AppFailure? failure,
    bool clearFailure = false,
  }) => CloudClipsState(
    loading: loading ?? this.loading,
    days: days ?? this.days,
    day: day ?? this.day,
    loadingDay: loadingDay ?? this.loadingDay,
    clips: clips ?? this.clips,
    hour: clearHour ? null : (hour ?? this.hour),
    selected: clearSelected ? null : (selected ?? this.selected),
    source: clearSource ? null : (source ?? this.source),
    progress: clearProgress ? null : (progress ?? this.progress),
    failure: clearFailure ? null : (failure ?? this.failure),
  );

  @override
  List<Object?> get props => [
    loading,
    days,
    day,
    loadingDay,
    clips,
    hour,
    selected,
    source,
    progress,
    failure,
  ];
}

/// A camera's cloud clips (contracts/hub-api.md → Cloud recording): the
/// days with clips, a day's clips, and the one being watched. The hub lists
/// them from the bucket and decrypts what it plays.
class CloudClipsCubit extends Cubit<CloudClipsState> {
  CloudClipsCubit(
    HubRepository hub, {
    required this.cameraId,
    required Clock clock,
    required Sharer sharer,
    GallerySaver gallery = const UnavailableGallerySaver(),
    Future<bool> Function(String keyId)? resendKeys,
  }) : _hub = hub,
       _clock = clock,
       _sharer = sharer,
       _gallery = gallery,
       _resendKeys = resendKeys,
       super(const CloudClipsState());

  final HubRepository _hub;
  final Clock _clock;
  final Sharer _sharer;
  final GallerySaver _gallery;

  /// Gives the hub inside the app this phone's keys again when they hold
  /// the one a clip needs (it forgets them when it restarts); true when sent.
  final Future<bool> Function(String keyId)? _resendKeys;
  final String cameraId;
  var _play = 0;

  /// This month and the last (retention reaches back at most 90 days, but
  /// most plans keep a few weeks).
  ///
  /// [atLeast]: how long the loading shows. Retry gives it one: the hub can
  /// answer the same within a frame, and the tap would look dead.
  Future<void> load({Duration atLeast = Duration.zero}) async {
    emit(state.copyWith(loading: true, clearFailure: true));
    final shown = atLeast > Duration.zero
        ? Future<void>.delayed(atLeast)
        : null;
    final now = _clock.now().toLocal();
    final months = [
      DateTime(now.year, now.month),
      DateTime(now.year, now.month - 1),
    ];
    final results = await Future.wait([
      for (final m in months) _hub.cloudClipDays(cameraId, m),
    ]);
    if (shown != null) await shown;
    if (isClosed) return;
    final days = <DateTime>[
      for (final (i, r) in results.indexed)
        for (final d in r.valueOrNull ?? const <int>[])
          DateTime(months[i].year, months[i].month, d),
    ]..sort((a, b) => b.compareTo(a));
    emit(
      state.copyWith(
        loading: false,
        days: days,
        failure: results.map((r) => r.failureOrNull).nonNulls.firstOrNull,
      ),
    );
    if (days.isNotEmpty) await selectDay(days.first);
  }

  Future<void> selectDay(DateTime day) async {
    _play++;
    emit(
      state.copyWith(
        day: day,
        loadingDay: true,
        clips: const [],
        clearHour: true,
        clearSelected: true,
        clearSource: true,
        clearProgress: true,
        clearFailure: true,
      ),
    );
    final r = await _hub.cloudClips(cameraId, day);
    if (isClosed || state.day != day) return;
    final list = [...r.valueOrNull ?? const <CloudClip>[]]
      ..sort((a, b) => b.startedAt.compareTo(a.startedAt));
    final next = state.copyWith(
      loadingDay: false,
      clips: list,
      failure: r.failureOrNull,
    );
    emit(next.byHour ? next.copyWith(hour: next.hours.first) : next);
  }

  void selectHour(int hour) => emit(state.copyWith(hour: hour));

  Future<void> play(CloudClip clip) async {
    final token = ++_play;
    emit(
      state.copyWith(
        selected: clip,
        clearSource: true,
        progress: 0,
        clearFailure: true,
      ),
    );
    Future<Result<ClipSource>> fetch() => _hub.cloudClipVideo(
      cameraId,
      clip,
      onProgress: (p) {
        if (!isClosed && token == _play) emit(state.copyWith(progress: p));
      },
    );
    var r = await fetch();
    if (isClosed || token != _play) return;
    // The hub inside the app restarted and forgot the keys: give them again
    // when this phone has the one it needs, and try once more.
    if (r.failureOrNull?.detail case NeedsKey(:final keyId)) {
      if (await _resendKeys?.call(keyId) ?? false) {
        if (isClosed || token != _play) return;
        r = await fetch();
        if (isClosed || token != _play) return;
      }
    }
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(source: value, clearProgress: true));
      case Err(:final failure):
        emit(state.copyWith(failure: failure, clearProgress: true));
    }
  }

  /// Plays the selected clip again (its key came: a code or a key file).
  Future<void> retry() async {
    final clip = state.selected;
    if (clip != null) await play(clip);
  }

  String _name(CloudClip clip) {
    final t = clip.startedAt.toUtc();
    String two(int n) => n.toString().padLeft(2, '0');
    return 'camstead-${t.year}${two(t.month)}${two(t.day)}-'
        '${two(t.hour)}${two(t.minute)}${two(t.second)}.mp4';
  }

  /// The system share sheet: save it to Files or Photos, or send it.
  Future<void> share() async {
    final source = state.source;
    final clip = state.selected;
    if (source == null || clip == null) return;
    await _sharer.shareVideo(source, name: _name(clip));
  }

  /// Straight to Photos or the gallery; null while nothing plays.
  Future<SaveOutcome?> saveToGallery() async {
    final source = state.source;
    final clip = state.selected;
    if (source == null || clip == null) return null;
    return await _gallery.saveVideo(source, name: _name(clip));
  }
}
