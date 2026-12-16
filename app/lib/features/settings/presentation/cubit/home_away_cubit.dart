import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/kept_reads.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum HomeAwayEffect { saved, failed, notHome, locationDenied, locationOff }

class HomeAwayState extends Equatable {
  const HomeAwayState({
    this.loading = true,
    this.automation,
    this.mode,
    this.devices = const [],
    this.sharing = false,
    this.location = false,
    this.busy = false,
    this.phoneTimeZone,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final ModeAutomation? automation;
  final ModeState? mode;
  final List<Device> devices;

  /// This phone shares its presence with the hub.
  final bool sharing;

  /// A geofence around home reports even with the app closed.
  final bool location;

  /// A change is on its way to the hub.
  final bool busy;
  final String? phoneTimeZone;
  final AppFailure? failure;
  final HomeAwayEffect? effect;
  final int effectId;

  /// Phones that share their presence, this one first.
  List<Device> get sharers => [
    ...devices.where((d) => d.current && d.presence != null),
    ...devices.where((d) => !d.current && d.presence != null),
  ];

  HomeAwayState copyWith({
    bool? loading,
    ModeAutomation? automation,
    ModeState? mode,
    List<Device>? devices,
    bool? sharing,
    bool? location,
    bool? busy,
    String? phoneTimeZone,
    AppFailure? failure,
    HomeAwayEffect? effect,
  }) => HomeAwayState(
    loading: loading ?? this.loading,
    automation: automation ?? this.automation,
    mode: mode ?? this.mode,
    devices: devices ?? this.devices,
    sharing: sharing ?? this.sharing,
    location: location ?? this.location,
    busy: busy ?? this.busy,
    phoneTimeZone: phoneTimeZone ?? this.phoneTimeZone,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    automation,
    mode,
    devices,
    sharing,
    location,
    busy,
    phoneTimeZone,
    failure,
    effect,
    effectId,
  ];
}

/// Settings → Home & Away: presence sharing, the household rule and the
/// schedule. Saving is owner-only; any phone can share its presence.
class HomeAwayCubit extends Cubit<HomeAwayState>
    with ReloadsKeptReads<HomeAwayState> {
  HomeAwayCubit(
    HubRepository hub, {
    required this.reporter,
    required this.timeZone,
  }) : _hub = hub,
       super(const HomeAwayState()) {
    reloadOnRefresh(_hub, load);
    _sub = _hub.updates.listen((u) {
      if (u case ModeChanged(:final mode) when !isClosed) {
        emit(state.copyWith(mode: mode));
      }
    });
  }

  final HubRepository _hub;
  final PresenceReporter reporter;
  final Future<String> Function() timeZone;
  late final StreamSubscription<HubUpdate> _sub;

  HubRole get role => _hub.role;

  Future<void> load() async {
    final automationF = _hub.automation();
    final modeF = _hub.mode();
    final devicesF = _hub.devices();
    final zoneF = timeZone();
    final automation = await automationF;
    final mode = await modeF;
    final devices = await devicesF;
    final zone = await zoneF;
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        automation: automation.valueOrNull,
        mode: mode.valueOrNull,
        devices: devices.valueOrNull,
        sharing: reporter.sharing(_hub.hubId),
        location: reporter.usesLocation(_hub.hubId),
        phoneTimeZone: zone,
        failure:
            automation.failureOrNull ??
            mode.failureOrNull ??
            devices.failureOrNull,
      ),
    );
  }

  Future<void> setSharing({required bool value}) async {
    if (state.busy) return;
    emit(state.copyWith(busy: true, sharing: value));
    final r = await reporter.setSharing(_hub, value: value);
    if (isClosed) return;
    switch (r) {
      case Ok():
        final devices = await _hub.devices();
        final mode = await _hub.mode();
        if (isClosed) return;
        emit(
          state.copyWith(
            busy: false,
            devices: devices.valueOrNull,
            mode: mode.valueOrNull,
            location: reporter.usesLocation(_hub.hubId),
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            sharing: !value,
            failure: failure,
            effect: HomeAwayEffect.failed,
          ),
        );
    }
  }

  /// Turns the geofence around home on (at home only) or off.
  Future<void> setLocation({required bool value}) async {
    if (state.busy) return;
    emit(state.copyWith(busy: true, location: value));
    final r = await reporter.setLocation(_hub, value: value);
    if (isClosed) return;
    switch (r) {
      case Ok():
        emit(state.copyWith(busy: false));
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            location: !value,
            failure: failure,
            effect: switch (failure.code) {
              PresenceReporter.notHome => HomeAwayEffect.notHome,
              PresenceReporter.locationDenied => HomeAwayEffect.locationDenied,
              PresenceReporter.locationOff => HomeAwayEffect.locationOff,
              _ => HomeAwayEffect.failed,
            },
          ),
        );
    }
  }

  Future<void> setHousehold({required bool value}) async {
    final current = state.automation;
    if (current == null) return;
    await _save(current.copyWith(presence: value));
  }

  /// Adds a rule ([index] null) or replaces one.
  Future<void> saveRule(ScheduleRule rule, {int? index}) async {
    final current = state.automation;
    if (current == null) return;
    final rules = [...current.schedule];
    if (index == null) {
      rules.add(rule);
    } else {
      rules[index] = rule;
    }
    // A first rule on a hub still in UTC follows this phone.
    final zone = current.timeZone == 'UTC' && current.schedule.isEmpty
        ? state.phoneTimeZone ?? current.timeZone
        : current.timeZone;
    await _save(current.copyWith(schedule: rules, timeZone: zone));
  }

  Future<void> deleteRule(int index) async {
    final current = state.automation;
    if (current == null) return;
    await _save(
      current.copyWith(schedule: [...current.schedule]..removeAt(index)),
    );
  }

  /// Runs the schedule in this phone's time zone.
  Future<void> usePhoneTimeZone() async {
    final current = state.automation;
    final zone = state.phoneTimeZone;
    if (current == null || zone == null || zone == current.timeZone) return;
    await _save(current.copyWith(timeZone: zone));
  }

  Future<void> _save(ModeAutomation next) async {
    if (state.busy) return;
    final before = state.automation;
    emit(state.copyWith(busy: true, automation: next));
    final r = await _hub.setAutomation(next);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            busy: false,
            automation: value,
            effect: HomeAwayEffect.saved,
          ),
        );
      case Err(:final failure):
        emit(
          HomeAwayState(
            loading: false,
            automation: before,
            mode: state.mode,
            devices: state.devices,
            sharing: state.sharing,
            location: state.location,
            phoneTimeZone: state.phoneTimeZone,
            failure: failure,
            effect: HomeAwayEffect.failed,
            effectId: state.effectId + 1,
          ),
        );
    }
  }

  @override
  Future<void> close() async {
    await _sub.cancel();
    await super.close();
  }
}
