import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/alerts/kept_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum AlertsEffect { failed, copied }

class AlertsState extends Equatable {
  const AlertsState({
    required this.now,
    this.loading = true,
    this.known = false,
    this.access,
    this.settings = const NotificationSettings(cameras: {}),
    this.cameras = const [],
    this.mode,
    this.pictures = const {},
    this.zone,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// The hub answered with this phone's settings at least once: before
  /// that, or when it never does, nothing says what a camera alerts.
  final bool known;

  /// May this phone show alerts at all? Null: not read yet, or not asked.
  final AlertAccess? access;
  final NotificationSettings settings;
  final List<Camera> cameras;

  /// What the home is set to; null while unknown.
  final HubMode? mode;

  /// Each camera's latest picture, as it comes.
  final Map<String, Uint8List> pictures;

  /// When this state was made: snoozes end by it.
  final DateTime now;

  /// This phone's time zone, once known.
  final String? zone;
  final AppFailure? failure;
  final AlertsEffect? effect;
  final int effectId;

  /// No mode known alerts as Home does (the hub's rule).
  HubMode get modeNow => mode ?? HubMode.home;

  Camera? camera(String id) => cameras.where((c) => c.id == id).firstOrNull;

  CameraAlerts of(Camera camera) => settings.alertsFor(camera);

  bool snoozed(Camera camera) => of(camera).snoozedAt(now);

  /// The cameras that would alert this phone right now.
  int get ready => cameras.where((c) => of(c).ready(modeNow, now)).length;

  /// Quiet hours are on, until then (only in this phone's own zone: another
  /// zone's clock isn't known here).
  DateTime? get quietUntil {
    final quiet = settings.quietHours;
    if (quiet == null || zone != quiet.timeZone) return null;
    return quiet.quietUntil(now.toLocal());
  }

  bool get hasDoorbell =>
      cameras.any((c) => c.capabilities.detections.contains(Detection.visitor));

  AlertsState copyWith({
    required DateTime now,
    bool? loading,
    bool? known,
    AlertAccess? access,
    NotificationSettings? settings,
    List<Camera>? cameras,
    HubMode? mode,
    Map<String, Uint8List>? pictures,
    String? zone,
    AppFailure? failure,
    AlertsEffect? effect,
  }) => AlertsState(
    now: now,
    loading: loading ?? this.loading,
    known: known ?? this.known,
    access: access ?? this.access,
    settings: settings ?? this.settings,
    cameras: cameras ?? this.cameras,
    mode: mode ?? this.mode,
    pictures: pictures ?? this.pictures,
    zone: zone ?? this.zone,
    failure: failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    now,
    loading,
    known,
    access,
    settings,
    cameras,
    mode,
    pictures,
    zone,
    failure,
    effect,
    effectId,
  ];
}

/// Settings → Alerts and a camera's alerts: what this phone hears about
/// from the active hub, per camera, mode and kind, its snoozes and quiet
/// hours. Each change is saved at once, one save at a time, naming only the
/// cameras it changes.
class AlertsCubit extends Cubit<AlertsState> {
  AlertsCubit(
    this._hub, {
    required LocalTimeZone timeZone,
    required Clock clock,
    Future<AlertAccess> Function()? access,
    KeptAlerts? kept,
  }) : _timeZone = timeZone,
       _clock = clock,
       _access = access,
       _kept = kept,
       super(AlertsState(now: clock.now()));

  final HubRepository _hub;
  final LocalTimeZone _timeZone;
  final Clock _clock;

  /// Reads whether this phone may alert (null: nothing says).
  final Future<AlertAccess> Function()? _access;

  /// The picks a camera had when its alerts were switched off here. Written
  /// before the save goes, forgotten only when the hub has answered a save
  /// that leaves the camera on: never because of a read, which can be older
  /// than the choice.
  final KeptAlerts? _kept;
  Future<void>? _keeping;
  StreamSubscription<HubUpdate>? _sub;
  Timer? _wake;

  /// Cameras changed since the last save was sent, and whether anything was.
  final _dirty = <String>{};
  var _unsaved = false;
  Future<bool>? _saving;
  var _snoozing = 0;

  /// What the hub last said, for when a save fails and it can't be asked.
  NotificationSettings? _told;

  /// Grows with each choice made here and each answer to one: a read asked
  /// before that is older than what's shown.
  var _version = 0;
  var _reads = 0;
  var _lastRead = 0;

  /// Whether the last [load] wanted pictures: a reconnect asks for the same.
  var _pictures = true;

  /// A choice the hub hasn't answered yet.
  bool get _busy => _unsaved || _saving != null || _snoozing > 0;

  @override
  void emit(AlertsState state) {
    super.emit(state);
    _wakeAtSnoozeEnd();
  }

  /// The page says "Snoozed until 4:30 PM" only until then.
  void _wakeAtSnoozeEnd() {
    _wake?.cancel();
    _wake = null;
    DateTime? next;
    for (final a in (state.settings.cameras ?? const {}).values) {
      final until = a.snoozedUntil;
      if (until == null || !until.isAfter(state.now)) continue;
      if (next == null || until.isBefore(next)) next = until;
    }
    if (next == null) return;
    _wake = Timer(next.difference(state.now), () {
      if (!isClosed) emit(state.copyWith(now: _clock.now()));
    });
  }

  /// [pictures]: each camera's latest picture too (the pages that show them).
  /// Settings read while a choice was on its way are not shown over it.
  Future<void> load({bool pictures = true}) async {
    if (isClosed) return;
    _pictures = pictures;
    _sub ??= _hub.updates.listen(_onUpdate);
    final version = _version;
    final read = ++_reads;
    final (settings, cameras, mode, zone, access) = await (
      _hub.notificationSettings(),
      _hub.cameras(),
      _mode(),
      _timeZone.name(),
      _readAccess(),
    ).wait;
    if (isClosed) return;
    final current = version == _version && !_busy && read > _lastRead
        ? settings.valueOrNull
        : null;
    if (current != null) {
      _lastRead = read;
      _told = current;
    }
    emit(
      state.copyWith(
        now: _clock.now(),
        loading: false,
        known: settings.valueOrNull != null ? true : null,
        access: access,
        settings: current,
        cameras: cameras.valueOrNull,
        mode: mode,
        zone: zone,
        failure: settings.failureOrNull ?? cameras.failureOrNull,
      ),
    );
    if (!pictures) return;
    await Future.wait([
      for (final c in state.cameras)
        if (c.isOnline &&
            c.capabilities.snapshot &&
            !c.isPrivate &&
            _hub.permissionsOn(c.id).live)
          _picture(c.id),
    ]);
  }

  /// Viewers and guests can't read Home/Away: the hub's own answer says it.
  Future<HubMode?> _mode() async => _hub.role.controls
      ? (await _hub.mode()).valueOrNull?.mode
      : (await _hub.hub()).valueOrNull?.mode;

  Future<void> _picture(String id) async {
    final bytes = (await _hub.snapshot(id)).valueOrNull;
    if (isClosed || bytes == null) return;
    emit(
      state.copyWith(
        now: _clock.now(),
        pictures: {...state.pictures, id: bytes},
      ),
    );
  }

  void _onUpdate(HubUpdate u) {
    if (isClosed) return;
    switch (u) {
      case ModeChanged(:final mode):
        emit(state.copyWith(now: _clock.now(), mode: mode.mode));
      // Saved on another page. A choice from here that's on its way stays:
      // its own answer comes, and the camera page reads again on the way back.
      case AlertsChanged(:final alerts) when !_busy:
        _show(alerts);
      case CameraRemoved(:final cameraId):
        unawaited(_kept?.forget(_hub.hubId, cameraId));
        emit(
          state.copyWith(
            now: _clock.now(),
            cameras: [
              for (final c in state.cameras)
                if (c.id != cameraId) c,
            ],
          ),
        );
      case Resynced() || ReadsRefreshed():
        unawaited(load(pictures: _pictures));
      default:
    }
  }

  /// The hub's own word on this phone's settings, newer than any read.
  void _show(NotificationSettings settings) {
    _version++;
    _told = settings;
    if (isClosed) return;
    emit(state.copyWith(now: _clock.now(), known: true, settings: settings));
  }

  /// One tick: [kind] on [cameraId] in [mode].
  Future<void> setKind(
    String cameraId,
    String kind,
    HubMode mode, {
    required bool on,
  }) async {
    final camera = state.camera(cameraId);
    if (camera == null) return;
    await _save(
      state.settings.withKind(camera, kind, mode, on: on, all: state.cameras),
      cameras: [cameraId],
    );
  }

  /// [cameraId] on or off for this phone in one go (`withCamera`). Off keeps
  /// the person's picks ([_keepPicks]); on brings them back. Picks that
  /// changed elsewhere meanwhile win: a camera that alerts already is left as
  /// it is.
  Future<void> setCamera(String cameraId, {required bool on}) async {
    final camera = state.camera(cameraId);
    if (camera == null || state.of(camera).anyOn == on) return;
    await _save(
      state.settings.withCamera(
        camera,
        on: on,
        kept: on ? _kept?.read(_hub.hubId, cameraId) : null,
      ),
      cameras: [cameraId],
    );
  }

  /// Keeps on this device what each of [ids] alerts now, if [next] leaves it
  /// with nothing (the switch, the last tick, another camera's copied).
  void _keepPicks(NotificationSettings next, List<String> ids) {
    final kept = _kept;
    if (kept == null) return;
    for (final id in ids) {
      final camera = state.camera(id);
      if (camera == null) continue;
      var picks = state.of(camera);
      if (!picks.anyOn || next.alertsFor(camera).anyOn) continue;
      // Only a kind the camera got while it was off alerts (the hub turns new
      // ones on by itself): the picks from before are still the person's.
      final before = kept.read(_hub.hubId, id);
      if (before != null &&
          !before.kinds.any(
            (k) => picks.home[k] == true || picks.away[k] == true,
          )) {
        picks = CameraAlerts(
          home: {...picks.home, ...before.home},
          away: {...picks.away, ...before.away},
        );
      }
      final last = _keeping;
      final keep = kept
          .keep(_hub.hubId, id, picks)
          .catchError((Object e) => Log.w('alerts', 'picks not kept: $e'));
      _keeping = last == null ? keep : last.then((_) => keep);
    }
  }

  /// The hub has these cameras' new picks: what was kept of a camera that
  /// alerts again is old, unless it was switched off again since.
  void _forgetPicks(NotificationSettings saved, Set<String> ids) {
    for (final id in ids.difference(_dirty)) {
      final camera = state.camera(id);
      if (camera == null || !saved.alertsFor(camera).anyOn) continue;
      unawaited(_kept?.forget(_hub.hubId, id));
    }
  }

  /// Whether this phone may alert; null when it can't be read.
  Future<AlertAccess?> _readAccess() async {
    final read = _access;
    if (read == null) return null;
    try {
      return await read();
    } on Object {
      return null;
    }
  }

  /// This camera's ticks on every other camera, for the kinds both have.
  Future<void> useOnAll(String cameraId) async {
    final camera = state.camera(cameraId);
    if (camera == null) return;
    final saved = await _save(
      state.settings.withCopies(camera, state.cameras),
      cameras: [
        for (final c in state.cameras)
          if (c.id != cameraId) c.id,
      ],
    );
    if (isClosed || !saved) return;
    emit(state.copyWith(now: _clock.now(), effect: AlertsEffect.copied));
  }

  /// Holds [cameraId]'s alerts (rings still come); null ends it.
  Future<void> snooze(String cameraId, SnoozeFor? howLong) async {
    final before = state.settings;
    final camera = state.camera(cameraId);
    if (camera == null || !before.perMode) return;
    final now = _clock.now();
    final minutes = howLong?.minutes(now.toLocal()) ?? 0;
    _version++;
    _snoozing++;
    emit(
      state.copyWith(
        now: now,
        settings: before.copyWith(
          cameras: {
            ...before.cameras!,
            cameraId: state
                .of(camera)
                .withSnooze(
                  minutes == 0 ? null : now.add(Duration(minutes: minutes)),
                ),
          },
        ),
      ),
    );
    await _saving;
    final r = await _hub.snoozeAlerts(cameraId, minutes: minutes);
    _snoozing--;
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        if (!_busy) _show(value);
      // A newer choice waits to be sent: only the snooze goes back.
      case Err(:final failure) when _unsaved:
        final settings = state.settings;
        emit(
          state.copyWith(
            now: _clock.now(),
            settings: settings.copyWith(
              cameras: {
                ...settings.cameras!,
                cameraId: state
                    .of(camera)
                    .withSnooze(before.cameras?[cameraId]?.snoozedUntil),
              },
            ),
            failure: failure,
            effect: AlertsEffect.failed,
          ),
        );
      case Err(:final failure):
        await _refused(failure);
    }
  }

  /// A picture with each alert (sealed through the hub's helper), or words
  /// only.
  Future<void> setPictures({required bool on}) =>
      _save(state.settings.copyWith(pictures: on));

  Future<void> setQuietHours({required bool on}) async {
    if (!on) {
      await _save(state.settings.copyWith(clearQuietHours: true));
      return;
    }
    final zone = await _timeZone.name();
    if (isClosed) return;
    await _save(state.settings.copyWith(quietHours: GuestHours.nights(zone)));
  }

  /// A day can't be left with none: the last one stays.
  Future<void> toggleDay(Weekday day) async {
    final hours = state.settings.quietHours;
    if (hours == null) return;
    final days = {...hours.days};
    if (!days.remove(day)) days.add(day);
    if (days.isEmpty) return;
    await _save(
      state.settings.copyWith(
        quietHours: hours.copyWith(
          days: Weekday.values.where(days.contains).toList(),
        ),
      ),
    );
  }

  /// `HH:MM`; the same start and end can't be saved, so it's ignored.
  Future<void> setTimes({String? start, String? end}) async {
    final hours = state.settings.quietHours;
    if (hours == null) return;
    final next = hours.copyWith(start: start, end: end);
    if (next.start == next.end) return;
    await _save(state.settings.copyWith(quietHours: next));
  }

  /// Shown at once; sent after the save before it. True once the hub has it.
  Future<bool> _save(
    NotificationSettings next, {
    List<String> cameras = const [],
  }) async {
    if (next == state.settings) return true;
    _keepPicks(next, cameras);
    _dirty.addAll(cameras);
    _unsaved = true;
    _version++;
    emit(state.copyWith(now: _clock.now(), settings: next));
    return await (_saving ??= _send());
  }

  /// Sends what's chosen until the hub has all of it, also after the page is
  /// gone. True when it took the last one.
  Future<bool> _send() async {
    var ok = true;
    try {
      while (_unsaved) {
        // The picks are on this device before the hub forgets them.
        while (_keeping != null) {
          final keeping = _keeping;
          _keeping = null;
          await keeping;
        }
        _unsaved = false;
        final changed = {..._dirty};
        _dirty.clear();
        final all = state.settings;
        final r = await _hub.setNotificationSettings(
          all.perMode
              ? all.copyWith(
                  cameras: {for (final id in changed) id: ?all.cameras![id]},
                )
              : all,
        );
        ok = r.isOk;
        switch (r) {
          case Ok(:final value):
            _forgetPicks(value, changed);
            // Changed again meanwhile: that save's answer is the one to show.
            if (_unsaved) {
              _told = value;
            } else {
              _show(value);
            }
          // Changed again meanwhile: it goes again with that.
          case Err() when _unsaved:
            _dirty.addAll(changed);
          case Err(:final failure):
            await _refused(failure);
        }
      }
    } finally {
      _saving = null;
    }
    return ok;
  }

  /// Shows what the hub really has (or last said, when it can't be asked),
  /// and why. A choice made meanwhile stays: it's sent next.
  Future<void> _refused(AppFailure failure) async {
    if (isClosed) return;
    final version = _version;
    final r = await _hub.notificationSettings();
    if (isClosed) return;
    final current = version == _version;
    if (current) {
      _version++;
      _told = r.valueOrNull ?? _told;
    }
    emit(
      state.copyWith(
        now: _clock.now(),
        settings: current ? _told : null,
        failure: failure,
        effect: AlertsEffect.failed,
      ),
    );
  }

  @override
  Future<void> close() {
    _wake?.cancel();
    unawaited(_sub?.cancel());
    return super.close();
  }
}
