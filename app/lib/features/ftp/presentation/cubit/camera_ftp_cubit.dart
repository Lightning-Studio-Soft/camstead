import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/email/presentation/cubit/camera_email_cubit.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class CameraFtpState extends Equatable {
  const CameraFtpState({
    this.loading = true,
    this.ftp,
    this.edits,
    this.saving = false,
    this.testing = false,
    this.failure,
    this.outcome,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final CameraFtp? ftp;
  final CameraFtpPatch? edits;
  final bool saving;
  final bool testing;
  final AppFailure? failure;
  final TestOutcome? outcome;
  final DeliveryEffect? effect;
  final int effectId;

  bool get dirty => edits != null && !edits!.empty;
  bool get busy => loading || saving || testing;

  bool get unsupported =>
      ftp == null && failure?.kind == FailureKind.unsupported;

  /// Camstead's cloud recording holds the camera's one FTP destination.
  bool get inUse => ftp?.cloudRecording ?? false;

  CameraFtp? get view {
    final f = ftp;
    final p = edits;
    if (f == null || p == null) return f;
    return f.applied(p, f.revision);
  }

  CameraFtpState _with({
    bool? loading,
    CameraFtp? ftp,
    CameraFtpPatch? edits,
    bool clearEdits = false,
    bool? saving,
    bool? testing,
    AppFailure? failure,
    bool clearFailure = false,
    TestOutcome? outcome,
    DeliveryEffect? effect,
  }) => CameraFtpState(
    loading: loading ?? this.loading,
    ftp: ftp ?? this.ftp,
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
    ftp,
    edits,
    saving,
    testing,
    failure,
    outcome,
    effect,
    effectId,
  ];
}

/// Camera settings → FTP upload: the camera's own uploads to a server of
/// the owner's (Reolink's FTP). The camera has one FTP destination: while
/// Camstead's cloud recording uses it (Phone only) the page only says so.
/// Changes wait for Save; only the owner saves or tests.
class CameraFtpCubit extends Cubit<CameraFtpState> {
  CameraFtpCubit(this.hub, this.cameraId) : super(const CameraFtpState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role == HubRole.owner && !state.inUse;

  Future<void> load() async {
    if (state.saving) return;
    emit(state._with(loading: true));
    final read = await hub.cameraFtp(cameraId);
    if (isClosed) return;
    emit(
      CameraFtpState(
        loading: false,
        ftp: read.valueOrNull,
        edits: read.valueOrNull?.cloudRecording ?? false ? null : state.edits,
        failure: read.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  void _edit(CameraFtpPatch Function(CameraFtpPatch p) change) {
    final f = state.ftp;
    if (f == null || state.busy || !canEdit) return;
    emit(
      state._with(
        edits: change(state.edits ?? CameraFtpPatch(revision: f.revision)),
      ),
    );
  }

  static CameraFtpPatch _copy(
    CameraFtpPatch p, {
    String? revision,
    bool? enabled,
    String? server,
    int? port,
    String? security,
    String? transfer,
    bool? anonymous,
    String? username,
    String? password,
    String? folder,
    String? stream,
    String? content,
    int? pictureIntervalSeconds,
    List<AlarmWeek>? schedule,
  }) => CameraFtpPatch(
    revision: revision ?? p.revision,
    enabled: enabled ?? p.enabled,
    server: server ?? p.server,
    port: port ?? p.port,
    security: security ?? p.security,
    transfer: transfer ?? p.transfer,
    anonymous: anonymous ?? p.anonymous,
    username: username ?? p.username,
    password: password ?? p.password,
    folder: folder ?? p.folder,
    stream: stream ?? p.stream,
    content: content ?? p.content,
    pictureIntervalSeconds: pictureIntervalSeconds ?? p.pictureIntervalSeconds,
    schedule: schedule ?? p.schedule,
  );

  void setEnabled({required bool on}) => _edit((p) => _copy(p, enabled: on));
  void setServer(String v) => _edit((p) => _copy(p, server: v.trim()));
  void setPort(int v) => _edit((p) => _copy(p, port: v));
  void setSecurity(String v) => _edit((p) => _copy(p, security: v));
  void setTransfer(String v) => _edit((p) => _copy(p, transfer: v));
  void setAnonymous({required bool on}) =>
      _edit((p) => _copy(p, anonymous: on));
  void setPassword(String v) => _edit((p) => _copy(p, password: v));
  void setStream(String v) => _edit((p) => _copy(p, stream: v));
  void setContent(String v) => _edit((p) => _copy(p, content: v));
  void setPictureInterval(int s) =>
      _edit((p) => _copy(p, pictureIntervalSeconds: s));

  /// No leading or trailing slash: the camera's rule.
  void setFolder(String v) {
    final next = v.trim().replaceAll(RegExp(r'^/+|/+$'), '');
    _edit((p) => _copy(p, folder: next));
  }

  /// The masked text handed back changes nothing.
  void setUsername(String v) {
    final next = v.trim();
    if (next == state.view?.username) return;
    _edit((p) => _copy(p, username: next));
  }

  void setWeek(AlarmWeek week) => _edit(
    (p) => _copy(
      p,
      schedule: [
        for (final w in p.schedule ?? const <AlarmWeek>[])
          if (w.trigger != week.trigger) w,
        week,
      ],
    ),
  );

  void discard() => emit(state._with(clearEdits: true));

  Future<void> save() async {
    final p = state.edits;
    if (p == null || p.empty || state.busy || !canEdit) return;
    emit(state._with(saving: true, clearFailure: true));
    final written = await hub.setCameraFtp(cameraId, p);
    if (isClosed) return;
    if (written.valueOrNull case final ftp?) {
      emit(
        CameraFtpState(
          loading: false,
          ftp: ftp,
          effect: DeliveryEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final failure = written.failureOrNull!;
    final fresh = await hub.cameraFtp(cameraId);
    if (isClosed) return;
    final ftp = fresh.valueOrNull ?? state.ftp;
    emit(
      CameraFtpState(
        loading: false,
        ftp: ftp,
        edits: ftp == null || ftp.cloudRecording
            ? null
            : _copy(p, revision: ftp.revision),
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? DeliveryEffect.changed
            : DeliveryEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }

  Future<void> test() async {
    if (state.dirty || state.busy || !canEdit || state.ftp == null) return;
    emit(state._with(testing: true, clearFailure: true));
    final r = await hub.testCameraFtp(cameraId);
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
