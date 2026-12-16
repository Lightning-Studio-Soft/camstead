import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What a save or a test said.
enum DeliveryEffect { saved, changed, failed, testSent, testFailed }

class CameraEmailState extends Equatable {
  const CameraEmailState({
    this.loading = true,
    this.email,
    this.edits,
    this.saving = false,
    this.testing = false,
    this.failure,
    this.outcome,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// As the camera has it (last read).
  final CameraEmail? email;

  /// What the owner changed and hasn't saved: a patch on [email].
  final CameraEmailPatch? edits;
  final bool saving;
  final bool testing;
  final AppFailure? failure;

  /// The last test's answer.
  final TestOutcome? outcome;
  final DeliveryEffect? effect;
  final int effectId;

  bool get dirty => edits != null && !edits!.empty;

  bool get busy => loading || saving || testing;

  bool get unsupported =>
      email == null && failure?.kind == FailureKind.unsupported;

  /// The settings as the screen shows them: with the unsaved changes.
  CameraEmail? get view {
    final e = email;
    final p = edits;
    if (e == null || p == null) return e;
    return e.applied(p, e.revision);
  }

  CameraEmailState _with({
    bool? loading,
    CameraEmail? email,
    CameraEmailPatch? edits,
    bool clearEdits = false,
    bool? saving,
    bool? testing,
    AppFailure? failure,
    bool clearFailure = false,
    TestOutcome? outcome,
    DeliveryEffect? effect,
  }) => CameraEmailState(
    loading: loading ?? this.loading,
    email: email ?? this.email,
    edits: clearEdits ? null : edits ?? this.edits,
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
    email,
    edits,
    saving,
    testing,
    failure,
    outcome,
    effect,
    effectId,
  ];
}

/// Camera settings → Email alerts, for a camera that mails by itself
/// (Reolink's own email): the server, the login (write-only password),
/// who gets mail, what's attached, how often and for which detections.
/// Changes wait for Save; only the owner saves or sends a test. A failed
/// save reloads what the camera has (the changes stay to try again), it's
/// never sent again by itself.
class CameraEmailCubit extends Cubit<CameraEmailState> {
  CameraEmailCubit(this.hub, this.cameraId) : super(const CameraEmailState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role == HubRole.owner;

  Future<void> load() async {
    if (state.saving) return;
    emit(state._with(loading: true));
    final read = await hub.cameraEmail(cameraId);
    if (isClosed) return;
    emit(
      CameraEmailState(
        loading: false,
        email: read.valueOrNull,
        edits: state.edits,
        failure: read.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  /// [change] applied to the unsaved edits.
  void _edit(CameraEmailPatch Function(CameraEmailPatch p) change) {
    final e = state.email;
    if (e == null || state.busy || !canEdit) return;
    final p = state.edits ?? CameraEmailPatch(revision: e.revision);
    emit(state._with(edits: change(p)));
  }

  static CameraEmailPatch _copy(
    CameraEmailPatch p, {
    bool? enabled,
    String? server,
    int? port,
    bool? tls,
    String? username,
    String? password,
    String? senderName,
    List<String?>? recipients,
    String? attachment,
    int? intervalSeconds,
    List<AlarmWeek>? schedule,
  }) => CameraEmailPatch(
    revision: p.revision,
    enabled: enabled ?? p.enabled,
    server: server ?? p.server,
    port: port ?? p.port,
    tls: tls ?? p.tls,
    username: username ?? p.username,
    password: password ?? p.password,
    senderName: senderName ?? p.senderName,
    recipients: recipients ?? p.recipients,
    attachment: attachment ?? p.attachment,
    intervalSeconds: intervalSeconds ?? p.intervalSeconds,
    schedule: schedule ?? p.schedule,
  );

  void setEnabled({required bool on}) => _edit((p) => _copy(p, enabled: on));
  void setServer(String v) => _edit((p) => _copy(p, server: v.trim()));
  void setPort(int v) => _edit((p) => _copy(p, port: v));
  void setTls({required bool on}) => _edit((p) => _copy(p, tls: on));
  void setSenderName(String v) => _edit((p) => _copy(p, senderName: v.trim()));
  void setAttachment(String v) => _edit((p) => _copy(p, attachment: v));
  void setInterval(int s) => _edit((p) => _copy(p, intervalSeconds: s));

  /// A new login; the camera shows the saved one masked, so the same text
  /// back means no change.
  void setUsername(String v) {
    final next = v.trim();
    if (next == state.view?.username) return;
    _edit((p) => _copy(p, username: next));
  }

  /// Write-only: `''` clears it.
  void setPassword(String v) => _edit((p) => _copy(p, password: v));

  /// Slot [i]: an address, or `''` to empty it. The masked text it showed,
  /// handed back, changes nothing.
  void setRecipient(int i, String v) {
    final e = state.email;
    if (e == null || i >= e.recipients.length) return;
    final next = v.trim();
    if (next == state.view!.recipients[i]) return;
    _edit((p) {
      final slots = [
        for (var s = 0; s < e.recipients.length; s++)
          if (p.recipients != null && s < p.recipients!.length)
            p.recipients![s]
          else
            null,
      ];
      slots[i] = next;
      return _copy(p, recipients: slots);
    });
  }

  void setWeek(AlarmWeek week) {
    _edit((p) {
      final weeks = [
        for (final w in p.schedule ?? const <AlarmWeek>[])
          if (w.trigger != week.trigger) w,
        week,
      ];
      return _copy(p, schedule: weeks);
    });
  }

  void discard() => emit(state._with(clearEdits: true));

  Future<void> save() async {
    final p = state.edits;
    if (p == null || p.empty || state.busy || !canEdit) return;
    emit(state._with(saving: true, clearFailure: true));
    final written = await hub.setCameraEmail(cameraId, p);
    if (isClosed) return;
    if (written.valueOrNull case final email?) {
      emit(
        CameraEmailState(
          loading: false,
          email: email,
          effect: DeliveryEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    // It may have reached the camera anyway: read what it has, keep the
    // changes on the fresh read to try again, never send them by itself.
    final failure = written.failureOrNull!;
    final fresh = await hub.cameraEmail(cameraId);
    if (isClosed) return;
    final email = fresh.valueOrNull ?? state.email;
    emit(
      CameraEmailState(
        loading: false,
        email: email,
        edits: email == null ? p : _rebased(p, email.revision),
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? DeliveryEffect.changed
            : DeliveryEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }

  static CameraEmailPatch _rebased(CameraEmailPatch p, String revision) =>
      CameraEmailPatch(
        revision: revision,
        enabled: p.enabled,
        server: p.server,
        port: p.port,
        tls: p.tls,
        username: p.username,
        password: p.password,
        senderName: p.senderName,
        recipients: p.recipients,
        attachment: p.attachment,
        intervalSeconds: p.intervalSeconds,
        schedule: p.schedule,
      );

  /// The camera's own test mail, with what it has saved.
  Future<void> test() async {
    if (state.dirty || state.busy || !canEdit || state.email == null) return;
    emit(state._with(testing: true, clearFailure: true));
    final r = await hub.testCameraEmail(cameraId);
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
