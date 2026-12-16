import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class RecordingsState extends Equatable {
  const RecordingsState({
    this.loading = true,
    this.stream = StreamKind.sub,
    this.days = const [],
    this.day,
    this.loadingDay = false,
    this.recordings = const [],
    this.selected,
    this.source,
    this.progress,
    this.failure,
  });

  final bool loading;

  /// Which of the card's files: Standard (sub) or HD (main). The camera
  /// records both at once.
  final StreamKind stream;

  /// Days with recordings, newest first (local midnight).
  final List<DateTime> days;
  final DateTime? day;
  final bool loadingDay;

  /// The day's recordings, newest first.
  final List<Recording> recordings;
  final Recording? selected;

  /// The selected recording, ready to play.
  final ClipSource? source;

  /// 0–1 while the selected recording downloads.
  final double? progress;
  final AppFailure? failure;

  RecordingsState copyWith({
    bool? loading,
    StreamKind? stream,
    List<DateTime>? days,
    DateTime? day,
    bool? loadingDay,
    List<Recording>? recordings,
    Recording? selected,
    bool clearSelected = false,
    ClipSource? source,
    bool clearSource = false,
    double? progress,
    bool clearProgress = false,
    AppFailure? failure,
    bool clearFailure = false,
  }) => RecordingsState(
    loading: loading ?? this.loading,
    stream: stream ?? this.stream,
    days: days ?? this.days,
    day: day ?? this.day,
    loadingDay: loadingDay ?? this.loadingDay,
    recordings: recordings ?? this.recordings,
    selected: clearSelected ? null : (selected ?? this.selected),
    source: clearSource ? null : (source ?? this.source),
    progress: clearProgress ? null : (progress ?? this.progress),
    failure: clearFailure ? null : (failure ?? this.failure),
  );

  @override
  List<Object?> get props => [
    loading,
    stream,
    days,
    day,
    loadingDay,
    recordings,
    selected,
    source,
    progress,
    failure,
  ];
}

/// A camera's SD card: the days it recorded, a day's recordings on a
/// timeline, and the one being watched, in Standard or HD; downloaded to
/// the gallery or shared.
class RecordingsCubit extends Cubit<RecordingsState> {
  RecordingsCubit(
    HubRepository hub, {
    required this.cameraId,
    required Clock clock,
    Sharer? sharer,
    GallerySaver gallery = const UnavailableGallerySaver(),
  }) : _hub = hub,
       _clock = clock,
       _sharer = sharer,
       _gallery = gallery,
       super(const RecordingsState());

  final HubRepository _hub;
  final Clock _clock;
  final Sharer? _sharer;
  final GallerySaver _gallery;
  final String cameraId;
  var _play = 0;

  /// This month and the last (the card usually holds a few weeks).
  Future<void> load() async {
    final now = _clock.now().toLocal();
    final months = [
      DateTime(now.year, now.month),
      DateTime(now.year, now.month - 1),
    ];
    // One after the other: cameras answer one search at a time.
    final results = <Result<List<int>>>[];
    for (final m in months) {
      results.add(await _hub.recordingDays(cameraId, m, stream: state.stream));
      if (isClosed) return;
    }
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
    if (days.isNotEmpty) await selectDay(days.first, play: true);
  }

  /// Standard or HD files of the same day (each a search of its own).
  /// Nothing plays until one is picked: an HD file is about three times
  /// the size, and the card is slow.
  Future<void> setStream(StreamKind stream) async {
    if (stream == state.stream || state.loading) return;
    emit(state.copyWith(stream: stream));
    final day = state.day;
    if (day != null) await selectDay(day);
  }

  /// [play]: start the newest recording (only when the screen opens: on a
  /// slow card, a download nobody asked for delays the one they pick).
  Future<void> selectDay(DateTime day, {bool play = false}) async {
    _play++;
    final stream = state.stream;
    emit(
      state.copyWith(
        day: day,
        loadingDay: true,
        recordings: const [],
        clearSelected: true,
        clearSource: true,
        clearProgress: true,
        clearFailure: true,
      ),
    );
    final r = await _hub.recordings(cameraId, day, stream: stream);
    if (isClosed || state.day != day || state.stream != stream) return;
    final list = [...r.valueOrNull ?? const <Recording>[]]
      ..sort((a, b) => b.start.compareTo(a.start));
    emit(
      state.copyWith(
        loadingDay: false,
        recordings: list,
        failure: r.failureOrNull,
      ),
    );
    if (play && list.isNotEmpty) await this.play(list.first);
  }

  Future<void> play(Recording recording) async {
    final token = ++_play;
    emit(
      state.copyWith(
        selected: recording,
        clearSource: true,
        progress: 0,
        clearFailure: true,
      ),
    );
    final r = await _hub.recordingVideo(
      cameraId,
      recording,
      onProgress: (p) {
        if (!isClosed && token == _play) emit(state.copyWith(progress: p));
      },
    );
    if (isClosed || token != _play) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(source: value, clearProgress: true));
      case Err(:final failure):
        emit(state.copyWith(failure: failure, clearProgress: true));
    }
  }

  String _name(Recording r) {
    final t = r.start.toUtc();
    String two(int n) => n.toString().padLeft(2, '0');
    return 'camstead-card-${t.year}${two(t.month)}${two(t.day)}-'
        '${two(t.hour)}${two(t.minute)}${two(t.second)}'
        '${r.stream == StreamKind.main.name ? '-hd' : ''}.mp4';
  }

  /// The one playing, to Photos or the gallery; null while none is ready.
  Future<SaveOutcome?> saveToGallery() async {
    final source = state.source;
    final r = state.selected;
    if (source == null || r == null) return null;
    return await _gallery.saveVideo(source, name: _name(r));
  }

  /// The system share sheet.
  Future<void> share() async {
    final source = state.source;
    final r = state.selected;
    if (source == null || r == null) return;
    await _sharer?.shareVideo(source, name: _name(r));
  }
}
