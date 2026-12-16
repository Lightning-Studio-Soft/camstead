import 'dart:async';

import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Where an export of 24/7 video is.
enum ExportPhase {
  /// Choosing the start and the end.
  pick,

  /// The hub joins the minutes.
  preparing,

  /// This phone fetches the file.
  downloading,

  /// The file is here: Download or Share.
  ready,
  failed,
}

class ExportSheetState extends Equatable {
  const ExportSheetState({
    required this.from,
    required this.to,
    required this.earliest,
    required this.latest,
    this.phase = ExportPhase.pick,
    this.export,
    this.progress,
    this.source,
    this.failure,
  });

  final DateTime from;
  final DateTime to;

  /// The span that can be picked: the continuous run's start and end.
  final DateTime earliest;
  final DateTime latest;
  final ExportPhase phase;
  final VideoExport? export;

  /// 0–1 while downloading.
  final double? progress;
  final ClipSource? source;
  final AppFailure? failure;

  Duration get length => to.difference(from);

  /// Something to export, up to an hour.
  bool get valid => length > Duration.zero && length <= maxExportSpan;

  ExportSheetState copyWith({
    DateTime? from,
    DateTime? to,
    ExportPhase? phase,
    VideoExport? export,
    double? progress,
    bool clearProgress = false,
    ClipSource? source,
    AppFailure? failure,
    bool clearFailure = false,
  }) => ExportSheetState(
    from: from ?? this.from,
    to: to ?? this.to,
    earliest: earliest,
    latest: latest,
    phase: phase ?? this.phase,
    export: export ?? this.export,
    progress: clearProgress ? null : (progress ?? this.progress),
    source: source ?? this.source,
    failure: clearFailure ? null : (failure ?? this.failure),
  );

  @override
  List<Object?> get props => [
    from,
    to,
    earliest,
    latest,
    phase,
    export,
    progress,
    source,
    failure,
  ];
}

/// History → Day → Export (2026-10-17): a start and an end within a run
/// of 24/7 video (at most an hour), the hub joins its minutes into one MP4
/// without re-encoding, this phone fetches it, then Download (to the
/// gallery) or Share. The hub's copy is deleted once it's here and the
/// sheet closes.
class ExportCubit extends Cubit<ExportSheetState> {
  ExportCubit(
    HubRepository hub, {
    required this.cameraId,
    required DateTime from,
    required DateTime to,
    required DateTime earliest,
    required DateTime latest,
    required Sharer sharer,
    GallerySaver gallery = const UnavailableGallerySaver(),
    this.pollEvery = const Duration(seconds: 1),
    this.maxPolls = 600,
  }) : _hub = hub,
       _sharer = sharer,
       _gallery = gallery,
       super(
         ExportSheetState(
           from: from,
           to: to,
           earliest: earliest,
           latest: latest,
         ),
       );

  /// The span the sheet opens with: from [at] (whole minutes) to five
  /// minutes later, inside [earliest]–[latest] and at most an hour.
  static (DateTime, DateTime) initialSpan(
    DateTime at,
    DateTime earliest,
    DateTime latest,
  ) {
    var from = DateTime.fromMillisecondsSinceEpoch(
      at.millisecondsSinceEpoch - at.millisecondsSinceEpoch % 60000,
      isUtc: true,
    );
    if (from.isBefore(earliest)) from = earliest;
    var to = from.add(const Duration(minutes: 5));
    if (to.isAfter(latest)) to = latest;
    if (!to.isAfter(from)) from = earliest;
    return (from, to);
  }

  final HubRepository _hub;
  final Sharer _sharer;
  final GallerySaver _gallery;
  final String cameraId;
  final Duration pollEvery;
  final int maxPolls;

  /// The hub's copy, deleted when the sheet closes.
  String? _created;

  DateTime _clamp(DateTime t) => t.isBefore(state.earliest)
      ? state.earliest
      : (t.isAfter(state.latest) ? state.latest : t);

  static const _minute = Duration(minutes: 1);

  /// A new start; the end follows to stay after it and within an hour.
  void setFrom(DateTime t) {
    if (state.phase != ExportPhase.pick) return;
    var from = _clamp(t);
    var to = state.to;
    if (!to.isAfter(from)) to = _clamp(from.add(_minute));
    // At the run's very end: the minute before it.
    if (!to.isAfter(from)) from = _clamp(to.subtract(_minute));
    if (to.difference(from) > maxExportSpan) to = from.add(maxExportSpan);
    emit(state.copyWith(from: from, to: to, clearFailure: true));
  }

  /// A new end; the start follows to stay before it and within an hour.
  void setTo(DateTime t) {
    if (state.phase != ExportPhase.pick) return;
    var to = _clamp(t);
    var from = state.from;
    if (!to.isAfter(from)) from = _clamp(to.subtract(_minute));
    // At the run's very start: the minute after it.
    if (!to.isAfter(from)) to = _clamp(from.add(_minute));
    if (to.difference(from) > maxExportSpan) from = to.subtract(maxExportSpan);
    emit(state.copyWith(from: from, to: to, clearFailure: true));
  }

  /// Asks the hub, waits while it joins the minutes, then fetches the file.
  Future<void> start() async {
    if (!state.valid ||
        state.phase == ExportPhase.preparing ||
        state.phase == ExportPhase.downloading) {
      return;
    }
    emit(
      state.copyWith(
        phase: ExportPhase.preparing,
        clearFailure: true,
        clearProgress: true,
      ),
    );
    final created = await _hub.createExport(
      cameraId,
      ExportRequest(from: state.from, to: state.to),
    );
    if (isClosed) {
      if (created.valueOrNull case final e?) unawaited(_hub.deleteExport(e.id));
      return;
    }
    var export = created.valueOrNull;
    if (export == null) return _fail(created.failureOrNull!);
    _created = export.id;
    emit(state.copyWith(export: export));
    for (var i = 0; export!.state == ExportState.preparing; i++) {
      if (i >= maxPolls) {
        return _fail(const AppFailure(FailureKind.unknown, code: 'timeout'));
      }
      await Future<void>.delayed(pollEvery);
      if (isClosed) return;
      final polled = await _hub.export(export.id);
      if (isClosed) return;
      // A lost poll is asked again; the export itself is safe on the hub.
      export = polled.valueOrNull ?? export;
    }
    if (export.state == ExportState.failed) {
      return _fail(
        AppFailure(FailureKind.unknown, code: export.error ?? 'failed'),
      );
    }
    emit(
      state.copyWith(
        phase: ExportPhase.downloading,
        export: export,
        progress: 0,
      ),
    );
    final file = await _hub.exportVideo(
      export,
      onProgress: (p) {
        if (!isClosed) emit(state.copyWith(progress: p));
      },
    );
    if (isClosed) return;
    switch (file) {
      case Ok(:final value):
        emit(
          state.copyWith(
            phase: ExportPhase.ready,
            source: value,
            clearProgress: true,
          ),
        );
      case Err(:final failure):
        _fail(failure);
    }
  }

  void _fail(AppFailure failure) => emit(
    state.copyWith(
      phase: ExportPhase.failed,
      failure: failure,
      clearProgress: true,
    ),
  );

  /// After a failure: back to choosing (the span is kept).
  void again() {
    if (state.phase != ExportPhase.failed) return;
    emit(state.copyWith(phase: ExportPhase.pick, clearFailure: true));
  }

  String get _name {
    final t = (state.export?.startedAt ?? state.from).toUtc();
    String two(int n) => n.toString().padLeft(2, '0');
    return 'camstead-${t.year}${two(t.month)}${two(t.day)}-'
        '${two(t.hour)}${two(t.minute)}${two(t.second)}-'
        '${state.length.inMinutes}min.mp4';
  }

  /// To Photos or the gallery; null until the file is here.
  Future<SaveOutcome?> saveToGallery() async {
    final source = state.source;
    if (source == null) return null;
    return await _gallery.saveVideo(source, name: _name);
  }

  Future<void> share() async {
    final source = state.source;
    if (source == null) return;
    await _sharer.shareVideo(source, name: _name);
  }

  @override
  Future<void> close() {
    // The hub keeps its copy an hour at most; this phone has its own now.
    if (_created case final id?) unawaited(_hub.deleteExport(id));
    return super.close();
  }
}
