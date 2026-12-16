import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum TimelineEffect { failed }

class TimelineState extends Equatable {
  const TimelineState({
    required this.cameraId,
    required this.day,
    this.loading = true,
    this.loadingCard = false,
    this.retryingCard = false,
    this.timeline,
    this.at,
    this.playing,
    this.segment,
    this.source,
    this.offset = Duration.zero,
    this.progress,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final String cameraId;

  /// Local midnight of the day shown.
  final DateTime day;
  final bool loading;

  /// The SD card's recordings are still being read (they come after).
  final bool loadingCard;

  /// The card didn't answer (busy searching, or recording): it's read
  /// again in a moment, on its own.
  final bool retryingCard;
  final Timeline? timeline;

  /// Where the playhead is.
  final DateTime? at;

  /// What plays at [at], and for continuous video the minute it's in.
  final TimelineItem? playing;
  final HubClip? segment;
  final ClipSource? source;

  /// Where in [source] to start.
  final Duration offset;

  /// 0–1 while [playing] downloads.
  final double? progress;
  final AppFailure? failure;
  final TimelineEffect? effect;
  final int effectId;

  List<TimelineItem> get items => timeline?.items ?? const [];

  /// Anything that plays (not only gaps and events without video).
  bool get hasVideo => items.any(TimelineCubit.playable);

  /// The card couldn't be read and won't be tried again unless asked.
  bool get cardUnreachable =>
      !loadingCard &&
      !retryingCard &&
      timeline?.sources.sd == SourceStatus.unavailable;

  TimelineState copyWith({
    DateTime? day,
    bool? loading,
    bool? loadingCard,
    bool? retryingCard,
    Timeline? timeline,
    bool clearTimeline = false,
    DateTime? at,
    bool clearAt = false,
    TimelineItem? playing,
    HubClip? segment,
    ClipSource? source,
    Duration? offset,
    double? progress,
    bool clearPlaying = false,
    bool clearProgress = false,
    AppFailure? failure,
    bool clearFailure = false,
    TimelineEffect? effect,
  }) => TimelineState(
    cameraId: cameraId,
    day: day ?? this.day,
    loading: loading ?? this.loading,
    loadingCard: loadingCard ?? this.loadingCard,
    retryingCard: retryingCard ?? this.retryingCard,
    timeline: clearTimeline ? null : (timeline ?? this.timeline),
    at: clearAt ? null : (at ?? this.at),
    playing: clearPlaying ? null : (playing ?? this.playing),
    segment: clearPlaying ? null : (segment ?? this.segment),
    source: clearPlaying ? null : (source ?? this.source),
    offset: clearPlaying ? Duration.zero : (offset ?? this.offset),
    progress: clearPlaying || clearProgress
        ? null
        : (progress ?? this.progress),
    failure: clearFailure ? null : (failure ?? this.failure),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    cameraId,
    day,
    loading,
    loadingCard,
    retryingCard,
    timeline,
    at,
    playing,
    segment,
    source,
    offset,
    progress,
    failure,
    effect,
    effectId,
  ];
}

/// One camera's day in History (ADR 0036): the hub's continuous video,
/// event clips and manual recordings, the SD card's recordings and cloud
/// clips on one timeline. Scrubbing plays the best source at that moment:
/// the hub's own video first (fast, on the home network), then the cloud,
/// then the card (slow; a search pauses some cameras' video). A card that
/// doesn't answer is read again a few times, waiting longer each time,
/// before the page says so (with Retry).
class TimelineCubit extends Cubit<TimelineState> {
  TimelineCubit(
    HubRepository hub, {
    required String cameraId,
    required Clock clock,
    this.cardRetries = defaultCardRetries,
  }) : _hub = hub,
       _clock = clock,
       super(TimelineState(cameraId: cameraId, day: _midnight(clock.now())));

  final HubRepository _hub;
  final Clock _clock;

  /// The waits before each new read of a card that didn't answer. Each
  /// search pauses some cameras' video (the E1 Pro's), so only a few,
  /// spaced out.
  final List<Duration> cardRetries;
  static const defaultCardRetries = [
    Duration(seconds: 5),
    Duration(seconds: 15),
    Duration(seconds: 30),
  ];
  Timer? _cardRetry;

  /// Owners and admins set what's recorded (Camera settings).
  bool get manages => _hub.role.manages;
  var _load = 0;
  var _play = 0;

  /// For the export sheet (2026-10-17).
  HubRepository get hub => _hub;

  /// The run of 24/7 video under the playhead (its end included), to
  /// export from.
  TimelineContinuous? get exportable {
    final at = state.at;
    if (at == null) return null;
    return state.items
        .whereType<TimelineContinuous>()
        .where((r) => !at.isBefore(r.start) && !at.isAfter(r.end))
        .firstOrNull;
  }

  static DateTime _midnight(DateTime t) {
    final l = t.toLocal();
    return DateTime(l.year, l.month, l.day);
  }

  /// Video to play (gaps and events without video aren't).
  static bool playable(TimelineItem i) =>
      i is TimelineContinuous ||
      i is TimelineClip ||
      i is TimelineCloud ||
      i is TimelineSd;

  static int _rank(TimelineItem i) => switch (i) {
    TimelineContinuous() => 0,
    TimelineClip() => 1,
    TimelineCloud() => 2,
    TimelineSd() => 3,
    _ => 9,
  };

  /// What plays at [t]: the best source holding it, else the nearest.
  static TimelineItem? pick(List<TimelineItem> items, DateTime t) {
    final video = items.where(playable).toList();
    final holding = video.where((i) => i.contains(t)).toList()
      ..sort((a, b) => _rank(a).compareTo(_rank(b)));
    if (holding.isNotEmpty) return holding.first;
    TimelineItem? best;
    Duration? gap;
    for (final i in video) {
      final d = t.isBefore(i.start)
          ? i.start.difference(t)
          : t.difference(i.end);
      if (gap == null || d < gap || (d == gap && _rank(i) < _rank(best!))) {
        gap = d;
        best = i;
      }
    }
    return best;
  }

  /// Today.
  Future<void> load() => selectDay(_midnight(_clock.now()));

  Future<void> refresh() => selectDay(state.day);

  /// The hub and cloud first, then the card.
  Future<void> selectDay(DateTime day) async {
    final token = ++_load;
    _play++;
    _cardRetry?.cancel();
    emit(
      state.copyWith(
        day: day,
        loading: true,
        loadingCard: false,
        retryingCard: false,
        clearTimeline: true,
        clearAt: true,
        clearPlaying: true,
        clearFailure: true,
      ),
    );
    final r = await _hub.timeline(
      state.cameraId,
      day,
      sources: const {TimelineSource.hub, TimelineSource.cloud},
    );
    if (isClosed || token != _load) return;
    final first = r.valueOrNull;
    if (first == null) {
      emit(state.copyWith(loading: false, failure: r.failureOrNull));
      return;
    }
    emit(state.copyWith(loading: false, loadingCard: true, timeline: first));
    await _readCard(token, attempt: 0);
  }

  /// The card's recordings of the day shown. One that doesn't answer is
  /// read again after [cardRetries]' next wait; after the last, it says so.
  Future<void> _readCard(int token, {required int attempt}) async {
    final card = await _hub.timeline(
      state.cameraId,
      state.day,
      sources: const {TimelineSource.sd},
    );
    if (isClosed || token != _load) return;
    final now = state.timeline;
    if (now == null) return;
    if (card case Ok(:final value)
        when value.sources.sd != SourceStatus.unavailable) {
      emit(
        state.copyWith(
          loadingCard: false,
          retryingCard: false,
          timeline: now.merge(value),
        ),
      );
      return;
    }
    final again = attempt < cardRetries.length;
    emit(
      state.copyWith(
        loadingCard: false,
        retryingCard: again,
        timeline: now.merge(
          Timeline(
            cameraId: now.cameraId,
            date: now.date,
            timeZone: now.timeZone,
            from: now.from,
            to: now.to,
            sources: const TimelineSources(
              hub: SourceStatus.skipped,
              sd: SourceStatus.unavailable,
            ),
          ),
        ),
      ),
    );
    if (!again) return;
    _cardRetry?.cancel();
    _cardRetry = Timer(cardRetries[attempt], () {
      if (isClosed || token != _load) return;
      unawaited(_readCard(token, attempt: attempt + 1));
    });
  }

  /// The card again, asked for (after the automatic tries).
  Future<void> retryCard() async {
    if (state.timeline == null || state.loadingCard || state.retryingCard) {
      return;
    }
    _cardRetry?.cancel();
    emit(state.copyWith(loadingCard: true));
    await _readCard(_load, attempt: 0);
  }

  @override
  Future<void> close() {
    _cardRetry?.cancel();
    return super.close();
  }

  /// The playhead while scrubbing (nothing loads until [playAt]).
  void scrub(DateTime t) {
    if (isClosed) return;
    emit(state.copyWith(at: _clamp(t)));
  }

  DateTime _clamp(DateTime t) {
    final tl = state.timeline;
    if (tl == null) return t;
    if (t.isBefore(tl.from)) return tl.from;
    final end = tl.to.isAfter(_clock.now()) ? _clock.now() : tl.to;
    return t.isAfter(end) ? end : t;
  }

  /// Plays what's at [t] (or nearest to it), from that moment.
  Future<void> playAt(DateTime t) async {
    final at = _clamp(t);
    final item = pick(state.items, at);
    if (item == null) {
      emit(state.copyWith(at: at, clearPlaying: true));
      return;
    }
    final from = at.isBefore(item.start)
        ? item.start
        : (at.isAfter(item.end) ? item.start : at);
    await _playFrom(item, from);
  }

  /// Plays [item] (a tap on it, its row in the list), from [at] when
  /// that's in it, else from its start.
  Future<void> playItem(TimelineItem item, [DateTime? at]) async {
    if (!playable(item)) return;
    final t = at ?? item.start;
    await _playFrom(
      item,
      t.isBefore(item.start) || t.isAfter(item.end) ? item.start : t,
    );
  }

  Future<void> _playFrom(TimelineItem item, DateTime from) async {
    final token = ++_play;
    emit(
      state
          .copyWith(at: from, clearPlaying: true, clearFailure: true)
          .copyWith(playing: item, progress: 0),
    );
    void onProgress(double p) {
      if (!isClosed && token == _play) emit(state.copyWith(progress: p));
    }

    final cameraId = state.cameraId;
    HubClip? segment;
    final Result<ClipSource> r;
    var startOf = item.start;
    switch (item) {
      case TimelineContinuous():
        final segs = await _hub.segments(cameraId, from, limit: 2);
        if (isClosed || token != _play) return;
        segment = segs.valueOrNull?.firstOrNull;
        if (segment == null) {
          emit(
            state.copyWith(
              clearPlaying: true,
              failure: segs.failureOrNull,
              effect: segs.failureOrNull == null ? null : TimelineEffect.failed,
            ),
          );
          return;
        }
        startOf = segment.startedAt;
        r = await _hub.clipVideo(segment, onProgress: onProgress);
      case TimelineClip(:final clipId):
        final clip = await _hub.clip(clipId);
        if (isClosed || token != _play) return;
        switch (clip) {
          case Ok(:final value):
            r = await _hub.clipVideo(value, onProgress: onProgress);
          case Err(:final failure):
            r = Err(failure);
        }
      case TimelineCloud():
        r = await _hub.cloudClipVideo(
          cameraId,
          CloudClip(
            id: item.cloudClipId,
            cameraId: cameraId,
            stream: item.stream,
            kind: item.kind,
            startedAt: item.start,
            durationMs: item.end.difference(item.start).inMilliseconds,
            sizeBytes: 0,
            sealed: item.cloudClipId.endsWith('.sealed'),
          ),
          onProgress: onProgress,
        );
      case TimelineSd():
        r = await _hub.recordingVideo(
          cameraId,
          item.recording,
          onProgress: onProgress,
        );
      case TimelineEvent() || TimelineGap():
        return;
    }
    if (isClosed || token != _play) return;
    switch (r) {
      case Ok(:final value):
        // From its start when that's within a frame or two of it (the next
        // minute after one ends).
        final into = from.difference(startOf);
        final offset = into > const Duration(milliseconds: 100)
            ? into
            : Duration.zero;
        emit(
          state.copyWith(
            segment: segment,
            source: value,
            offset: offset,
            at: startOf.add(offset),
            clearProgress: true,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            clearPlaying: true,
            failure: failure,
            effect: TimelineEffect.failed,
          ),
        );
    }
  }

  /// The player's position: the playhead follows it.
  void position(Duration p) {
    final playing = state.playing;
    if (isClosed || playing == null || state.source == null) return;
    final start = state.segment?.startedAt ?? playing.start;
    emit(state.copyWith(at: start.add(p)));
  }

  /// The source played to its end: continuous video goes on with the next
  /// minute when it joins on (no gap); anything else stops there.
  Future<void> ended() async {
    final seg = state.segment;
    if (seg == null) return;
    final end = seg.startedAt.add(Duration(milliseconds: seg.durationMs));
    final next = pick(state.items, end.add(const Duration(milliseconds: 1)));
    if (next is TimelineContinuous && next.contains(end)) {
      await playAt(end.add(const Duration(milliseconds: 1)));
    }
  }
}
