import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/onboarding/domain/setup_guide.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class SetupGuideState extends Equatable {
  const SetupGuideState({
    required this.setup,
    this.loaded = false,
    this.facts = const GuideFacts(),
    this.hidden = false,
    this.reopened = false,
  });

  final GuideSetup setup;

  /// Prefs and the phone's permission are read.
  final bool loaded;
  final GuideFacts facts;

  /// Hidden for now, never again, finished once, or an older home.
  final bool hidden;

  /// Settings → Setup guide opened it: it shows whatever is done, until
  /// it's closed or hidden.
  final bool reopened;

  List<GuideStep> get steps => guideSteps(setup);
  int get doneCount => steps.where(facts.done).length;
  bool get allDone => doneCount == steps.length;

  /// The first step still to do: the card highlights it.
  GuideStep? get next => steps.where((s) => !facts.done(s)).firstOrNull;

  /// The card shows: loaded, not hidden, and either opened from Settings or
  /// with a step left and (where adding
  /// cameras is a step) a first camera already there (before it, the
  /// cameras' own empty screen does the job).
  bool get visible =>
      loaded &&
      !hidden &&
      (reopened ||
          (!allDone &&
              (!steps.contains(GuideStep.camera) || facts.cameras > 0)));

  SetupGuideState copyWith({
    bool? loaded,
    GuideFacts? facts,
    bool? hidden,
    bool? reopened,
  }) => SetupGuideState(
    setup: setup,
    loaded: loaded ?? this.loaded,
    facts: facts ?? this.facts,
    hidden: hidden ?? this.hidden,
    reopened: reopened ?? this.reopened,
  );

  @override
  List<Object?> get props => [setup, loaded, facts, hidden, reopened];
}

/// The "Finish setting up" card on Cameras home (2026-12-04). Its
/// steps are ticked from the real state: the cameras, Home/Away and the
/// helper come from the cameras' list ([sync]); the phone's permission is
/// read here ([refreshAccess]), and on a computer the paired phones.
/// "Hide for now" and "Don't show again" are kept per hub in [LocalPrefs];
/// once every step is done it stays finished. Settings → Setup guide
/// ([reopen]) always shows it, every step done included, until it's closed
/// ([finish]).
class SetupGuideCubit extends Cubit<SetupGuideState> {
  SetupGuideCubit({
    required HubRepository hub,
    required LocalPrefs prefs,
    required AlertPermission permission,
    required GuideSetup setup,
    Clock clock = const Clock(),
    DateTime? pairedAt,
    bool Function()? hubKept,
  }) : _hub = hub,
       _prefs = prefs,
       _permission = permission,
       _clock = clock,
       _pairedAt = pairedAt,
       _hubKept = hubKept,
       super(SetupGuideState(setup: setup)) {
    reopened.addListener(_reopened);
  }

  /// Bumped by [reopen]: a guide already on screen reads its prefs again.
  static final reopened = ValueNotifier<int>(0);

  void _reopened() => unawaited(start());

  @override
  Future<void> close() {
    reopened.removeListener(_reopened);
    return super.close();
  }

  final HubRepository _hub;
  final LocalPrefs _prefs;
  final AlertPermission _permission;
  final Clock _clock;
  final DateTime? _pairedAt;
  final bool Function()? _hubKept;

  /// A home paired longer ago than this isn't new: no guide unless reopened.
  static const newFor = Duration(days: 30);

  /// "Hide for now" brings it back after this.
  static const hideFor = Duration(days: 3);

  static String hiddenUntilKey(String hubId) => 'guide.$hubId.hidden_until';
  static String dismissedKey(String hubId) => 'guide.$hubId.dismissed';
  static String doneKey(String hubId) => 'guide.$hubId.done';
  static String reopenedKey(String hubId) => 'guide.$hubId.reopened';

  /// Settings → Setup guide: shows the card again on that hub.
  static Future<void> reopen(LocalPrefs prefs, String hubId) async {
    await prefs.remove(hiddenUntilKey(hubId));
    await prefs.remove(dismissedKey(hubId));
    await prefs.remove(doneKey(hubId));
    await prefs.setBool(reopenedKey(hubId), value: true);
    reopened.value++;
  }

  /// The hub the guide is about (the alerts sheet sends its test there).
  HubRepository get hub => _hub;

  String get _id => _hub.hubId;

  Future<void> start() async {
    // The demo: no guide, and no phone permission to read.
    if (_hub.isDemo) {
      emit(
        state.copyWith(
          loaded: true,
          hidden: true,
          facts: state.facts.copyWith(access: AlertAccess.notNeeded),
        ),
      );
      return;
    }
    final facts = state.facts.copyWith(
      controls: _hub.role.controls,
      hubKept: _hubKept?.call(),
    );
    emit(
      state.copyWith(
        facts: facts,
        hidden: _hiddenByPrefs(),
        reopened: _prefs.getBool(reopenedKey(_id)) ?? false,
      ),
    );
    // Read even while hidden: the home's status line says it.
    final access = await _permission.status();
    if (isClosed) return;
    emit(
      state.copyWith(loaded: true, facts: state.facts.copyWith(access: access)),
    );
    await refreshPhones();
  }

  bool _hiddenByPrefs() {
    if (_prefs.getBool(dismissedKey(_id)) ?? false) return true;
    if (_prefs.getBool(doneKey(_id)) ?? false) return true;
    final until = DateTime.tryParse(
      _prefs.getString(hiddenUntilKey(_id)) ?? '',
    );
    if (until != null && _clock.now().isBefore(until)) return true;
    final reopened = _prefs.getBool(reopenedKey(_id)) ?? false;
    final paired = _pairedAt;
    if (!reopened &&
        paired != null &&
        _clock.now().difference(paired) > newFor) {
      return true;
    }
    return false;
  }

  /// The cameras' list changed: cameras, Home/Away, what alerts at Home, the
  /// helper.
  void sync({
    required int cameras,
    HubMode? mode,
    bool alertsAtHome = false,
    HubInfo? hub,
  }) {
    if (isClosed) return;
    final facts = state.facts.copyWith(
      cameras: cameras,
      away: mode == HubMode.away,
      alertsAtHome: alertsAtHome,
      awayReady: hub == null ? null : hub.helperUrl != null,
      hubKept: _hubKept?.call(),
    );
    _set(facts);
  }

  /// Back from the alerts sheet or the system's settings.
  Future<void> refreshAccess() async {
    if (_hub.isDemo) return;
    final access = await _permission.status();
    if (isClosed) return;
    _set(state.facts.copyWith(access: access, hubKept: _hubKept?.call()));
  }

  /// A computer's step 2: phones paired with the hub.
  Future<void> refreshPhones() async {
    if (state.setup != GuideSetup.desktop || state.hidden) return;
    final r = await _hub.devices();
    if (isClosed) return;
    final devices = r.valueOrNull;
    if (devices == null) return;
    final phones = devices
        .where(
          (d) => !d.current && (d.platform == 'android' || d.platform == 'ios'),
        )
        .length;
    _set(state.facts.copyWith(phones: phones));
  }

  void _set(GuideFacts facts) {
    final next = state.copyWith(facts: facts);
    emit(next);
    // Every step done once: finished for good on this hub. Opened from
    // Settings, it waits to be closed.
    if (next.loaded && !next.hidden && !next.reopened && next.allDone) {
      unawaited(_prefs.setBool(doneKey(_id), value: true));
    }
  }

  /// Close, once every step is done: finished, until Settings opens it.
  Future<void> finish() async {
    emit(state.copyWith(hidden: true, reopened: false));
    await _prefs.setBool(doneKey(_id), value: true);
    await _prefs.remove(reopenedKey(_id));
  }

  Future<void> hideForNow() async {
    emit(state.copyWith(hidden: true));
    await _prefs.setString(
      hiddenUntilKey(_id),
      _clock.now().add(hideFor).toUtc().toIso8601String(),
    );
  }

  Future<void> dontShowAgain() async {
    emit(state.copyWith(hidden: true));
    await _prefs.setBool(dismissedKey(_id), value: true);
  }
}
