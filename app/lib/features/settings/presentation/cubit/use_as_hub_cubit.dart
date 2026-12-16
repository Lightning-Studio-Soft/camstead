import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum UseAsHubEffect { on, off, failed }

class UseAsHubState extends Equatable {
  const UseAsHubState({
    this.on = false,
    this.busy = false,
    this.lan = const [],
    this.batteryUnrestricted = true,
    this.loginItem,
    this.tray = true,
    this.keepAwake = false,
    this.incoming,
    this.effect,
    this.effectId = 0,
  });

  /// This device is the hub of the home.
  final bool on;
  final bool busy;

  /// Where other phones at home reach it (`host:port`).
  final List<String> lan;

  /// Android won't put Camstead to sleep to save battery.
  final bool batteryUnrestricted;

  /// A computer (ADR 0109): whether the app opens at login. Null on phones.
  final LoginItemState? loginItem;

  /// A computer: its tray or menu-bar item shows (false: GNOME without
  /// the AppIndicator extension).
  final bool tray;

  /// A computer: it doesn't sleep while it's the hub.
  final bool keepAwake;

  /// Windows: phones at home may reach it through the firewall. Null where
  /// nothing was asked.
  final bool? incoming;

  final UseAsHubEffect? effect;
  final int effectId;

  UseAsHubState copyWith({
    bool? on,
    bool? busy,
    List<String>? lan,
    bool? batteryUnrestricted,
    LoginItemState? loginItem,
    bool? tray,
    bool? keepAwake,
    bool? incoming,
    UseAsHubEffect? effect,
  }) => UseAsHubState(
    on: on ?? this.on,
    busy: busy ?? this.busy,
    lan: lan ?? this.lan,
    batteryUnrestricted: batteryUnrestricted ?? this.batteryUnrestricted,
    loginItem: loginItem ?? this.loginItem,
    tray: tray ?? this.tray,
    keepAwake: keepAwake ?? this.keepAwake,
    incoming: incoming ?? this.incoming,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    on,
    busy,
    lan,
    batteryUnrestricted,
    loginItem,
    tray,
    keepAwake,
    incoming,
    effect,
    effectId,
  ];
}

/// Settings → Hub on the hub inside the app: "Use as hub" (ADR 0018). An old
/// Android phone kept at home becomes the hub: the same hub, cameras and
/// pairing, now on the home network for other phones, with away access and
/// alerts, kept running by a service. A computer the same (ADR 0109), kept
/// running by its tray and login item, optionally awake.
class UseAsHubCubit extends Cubit<UseAsHubState> {
  UseAsHubCubit({
    required this.phone,
    required this.keepAlive,
    required this.hub,
  }) : super(UseAsHubState(on: phone.home));

  final PhoneHub phone;
  final HubKeepAlive keepAlive;

  /// The hub as the app reaches it (away access is set through it).
  final HubRepository hub;

  UseAsHubState _with(KeepAliveStatus status, {List<String>? lan}) =>
      state.copyWith(
        on: true,
        lan: lan,
        batteryUnrestricted: status.batteryUnrestricted,
        loginItem: status.loginItem,
        tray: status.tray,
        keepAwake: status.keepAwake,
        incoming: status.incoming,
      );

  Future<void> load() async {
    if (!phone.home) {
      if (state.on && !isClosed) emit(state.copyWith(on: false, lan: const []));
      return;
    }
    try {
      // Answers for the running hub.
      final info = await phone.start();
      final status = await keepAlive.status();
      if (isClosed) return;
      emit(_with(status, lan: info.lan));
    } on Object catch (e) {
      Log.w('phone-hub', 'status unavailable', e);
    }
  }

  /// Turns it on. True when the owner hasn't chosen how to reach the hub
  /// away from home yet, so the screen asks next (as after pairing).
  Future<bool> turnOn() async {
    if (state.busy) return false;
    emit(state.copyWith(busy: true));
    try {
      final info = await phone.setHome(home: true);
      // The hub restarted under the app: reconnect now, not after the
      // socket's backoff.
      hub.nudge();
      // Windows: phones at home in through the firewall (asked once).
      final incoming = await keepAlive.allowIncoming();
      final status = await keepAlive.status();
      if (isClosed) return false;
      emit(
        _with(
          status,
          lan: info.lan,
        ).copyWith(busy: false, incoming: incoming, effect: UseAsHubEffect.on),
      );
      return switch (await hub.cloudSettings()) {
        Ok(:final value) => !value.chosen && !value.locked,
        Err() => false,
      };
    } on Object catch (e) {
      Log.w('phone-hub', 'use as hub failed', e);
      if (!isClosed) {
        emit(state.copyWith(busy: false, effect: UseAsHubEffect.failed));
      }
      return false;
    }
  }

  /// Back to this phone only: other phones lose it, this one keeps it.
  Future<void> turnOff() async {
    if (state.busy) return;
    emit(state.copyWith(busy: true));
    try {
      await phone.setHome(home: false);
      hub.nudge();
      if (!isClosed) {
        emit(
          state.copyWith(
            on: false,
            busy: false,
            lan: const [],
            effect: UseAsHubEffect.off,
          ),
        );
      }
    } on Object catch (e) {
      Log.w('phone-hub', 'stop using as hub failed', e);
      if (!isClosed) {
        emit(state.copyWith(busy: false, effect: UseAsHubEffect.failed));
      }
    }
  }

  Future<void> openBatterySettings() => keepAlive.openBatterySettings();

  /// After the owner comes back from Android's battery settings (or a
  /// computer's login items).
  Future<void> refreshBattery() async {
    if (!state.on) return;
    final status = await keepAlive.status();
    if (!isClosed) {
      emit(
        state.copyWith(
          batteryUnrestricted: status.batteryUnrestricted,
          loginItem: status.loginItem,
          tray: status.tray,
        ),
      );
    }
  }

  /// A computer: keep it awake while it's the hub. The switch shows what
  /// the computer holds.
  Future<void> setKeepAwake({required bool on}) async {
    emit(state.copyWith(keepAwake: on));
    final held = await keepAlive.setKeepAwake(on: on);
    if (!isClosed && held != on) emit(state.copyWith(keepAwake: held));
  }

  /// A computer: open at login, or not (needs approval: the system's page).
  Future<void> toggleOpenAtLogin() async {
    if (state.loginItem == LoginItemState.needsApproval) {
      await keepAlive.openBatterySettings();
      return;
    }
    final on = state.loginItem != LoginItemState.on;
    final now = await keepAlive.setOpenAtLogin(on: on);
    if (!isClosed && now != null) emit(state.copyWith(loginItem: now));
  }

  /// Windows: asks for the firewall rules again.
  Future<void> allowIncoming() async {
    final ok = await keepAlive.allowIncoming();
    if (!isClosed) emit(state.copyWith(incoming: ok));
  }
}
