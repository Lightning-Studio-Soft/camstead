import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/email/presentation/cubit/camera_email_cubit.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class HubEmailState extends Equatable {
  const HubEmailState({
    this.loading = true,
    this.settings,
    this.draft,
    this.cameras = const [],
    this.saving = false,
    this.testing = false,
    this.failure,
    this.outcome,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// As the hub has it.
  final HubEmail? settings;

  /// The settings on screen (a new password in it until saved).
  final HubEmailRequest? draft;
  final List<Camera> cameras;
  final bool saving;
  final bool testing;
  final AppFailure? failure;
  final TestOutcome? outcome;
  final DeliveryEffect? effect;
  final int effectId;

  bool get busy => loading || saving || testing;

  /// The hub inside the app in Phone only mails nothing.
  bool get unavailable => settings != null && !settings!.available;

  bool get dirty =>
      draft != null && settings != null && draft != settings!.request;

  /// A password is set, saved or about to be.
  bool get hasPassword => draft?.password != null
      ? draft!.password!.isNotEmpty
      : (settings?.hasPassword ?? false);

  /// Enough to save it on: a server, a sender and someone to mail.
  bool get complete =>
      draft != null &&
      draft!.server.isNotEmpty &&
      draft!.from.isNotEmpty &&
      draft!.recipients.isNotEmpty;

  HubEmailState _with({
    bool? loading,
    HubEmail? settings,
    HubEmailRequest? draft,
    List<Camera>? cameras,
    bool? saving,
    bool? testing,
    AppFailure? failure,
    bool clearFailure = false,
    TestOutcome? outcome,
    DeliveryEffect? effect,
  }) => HubEmailState(
    loading: loading ?? this.loading,
    settings: settings ?? this.settings,
    draft: draft ?? this.draft,
    cameras: cameras ?? this.cameras,
    saving: saving ?? this.saving,
    testing: testing ?? this.testing,
    failure: clearFailure ? null : failure ?? this.failure,
    outcome: outcome ?? this.outcome,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    settings,
    draft,
    cameras,
    saving,
    testing,
    failure,
    outcome,
    effect,
    effectId,
  ];
}

/// Settings → Email: the hub mails alerts itself, for the cameras and
/// detections chosen (a camera's own Email page edits its line), with the
/// event's picture. Its mail follows Away mode like pushes. The owner's
/// alone; the password is write-only. Changes wait for Save.
class HubEmailCubit extends Cubit<HubEmailState> {
  HubEmailCubit(this.hub, {LocalTimeZone? timeZone})
    : _timeZone = timeZone,
      super(const HubEmailState());

  final HubRepository hub;
  final LocalTimeZone? _timeZone;

  bool get canEdit => hub.role == HubRole.owner;

  Future<void> load() async {
    if (state.saving) return;
    emit(state._with(loading: true));
    final (read, cameras) = await (hub.hubEmail(), hub.cameras()).wait;
    if (isClosed) return;
    final s = read.valueOrNull;
    emit(
      HubEmailState(
        loading: false,
        settings: s,
        draft: state.dirty ? state.draft : s?.request,
        cameras: cameras.valueOrNull ?? state.cameras,
        failure: read.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  void _edit(HubEmailRequest Function(HubEmailRequest d) change) {
    final d = state.draft;
    if (d == null || state.busy || !canEdit || state.unavailable) return;
    emit(state._with(draft: change(d)));
  }

  void setEnabled({required bool on}) => _edit((d) => d.copyWith(enabled: on));
  void setServer(String v) => _edit((d) => d.copyWith(server: v.trim()));
  void setPort(int v) => _edit((d) => d.copyWith(port: v));

  /// Each security's usual port, unless the port was set by hand.
  void setSecurity(String v) => _edit((d) {
    const usual = {SmtpSecurity.tls: 465, SmtpSecurity.starttls: 587};
    final port = usual.values.contains(d.port) || d.port == 25
        ? usual[v] ?? d.port
        : d.port;
    return d.copyWith(security: v, port: port);
  });

  void setUsername(String v) => _edit((d) => d.copyWith(username: v.trim()));

  /// Write-only: `''` clears it.
  void setPassword(String v) => _edit((d) => d.copyWith(password: v));
  void setFrom(String v) => _edit((d) => d.copyWith(from: v.trim()));
  void setInterval(int s) => _edit((d) => d.copyWith(intervalSeconds: s));
  void setPicture({required bool on}) => _edit((d) => d.copyWith(picture: on));

  /// Slot [i] (past the end: a new one); `''` removes it.
  void setRecipient(int i, String v) => _edit((d) {
    final list = [...d.recipients];
    final next = v.trim();
    if (i >= list.length) {
      if (next.isEmpty || list.length >= hubEmailMaxRecipients) return d;
      list.add(next);
    } else if (next.isEmpty) {
      list.removeAt(i);
    } else {
      list[i] = next;
    }
    return d.copyWith(recipients: list);
  });

  void setKinds(String cameraId, List<String> kinds) =>
      _edit((d) => d.withKinds(cameraId, kinds));

  Future<void> setQuietHours({required bool on}) async {
    if (!on) return _edit((d) => d.copyWith(clearQuietHours: true));
    final zone = await _timeZone?.name() ?? 'UTC';
    if (isClosed) return;
    _edit((d) => d.copyWith(quietHours: GuestHours.nights(zone)));
  }

  /// A day can't be left with none: the last one stays.
  void toggleDay(Weekday day) => _edit((d) {
    final hours = d.quietHours;
    if (hours == null) return d;
    final days = {...hours.days};
    if (!days.remove(day)) days.add(day);
    if (days.isEmpty) return d;
    return d.copyWith(
      quietHours: hours.copyWith(
        days: Weekday.values.where(days.contains).toList(),
      ),
    );
  });

  void setTimes({String? start, String? end}) => _edit((d) {
    final hours = d.quietHours;
    if (hours == null) return d;
    final next = hours.copyWith(start: start, end: end);
    return next.start == next.end ? d : d.copyWith(quietHours: next);
  });

  void discard() => emit(
    HubEmailState(
      loading: false,
      settings: state.settings,
      draft: state.settings?.request,
      cameras: state.cameras,
      effectId: state.effectId,
    ),
  );

  Future<void> save() async {
    final d = state.draft;
    if (d == null || !state.dirty || state.busy || !canEdit) return;
    emit(state._with(saving: true, clearFailure: true));
    final r = await hub.setHubEmail(d);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          HubEmailState(
            loading: false,
            settings: value,
            draft: value.request,
            cameras: state.cameras,
            effect: DeliveryEffect.saved,
            effectId: state.effectId + 1,
          ),
        );
      case Err(:final failure):
        emit(
          state._with(
            saving: false,
            failure: failure,
            effect: DeliveryEffect.failed,
          ),
        );
    }
  }

  /// The hub's test mail, with what it has saved.
  Future<void> test() async {
    if (state.dirty || state.busy || !canEdit || state.unavailable) return;
    emit(state._with(testing: true, clearFailure: true));
    final r = await hub.testHubEmail();
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state._with(
            testing: false,
            outcome: value,
            effect: value.ok
                ? DeliveryEffect.testSent
                : DeliveryEffect.testFailed,
          ),
        );
      case Err(:final failure):
        emit(
          state._with(
            testing: false,
            failure: failure,
            effect: DeliveryEffect.failed,
          ),
        );
    }
  }
}
