import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart' show Camera;
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What the account says about one camera's cloud recording, for the camera
/// page's tile and its sheet.
class CameraCloudState extends Equatable {
  const CameraCloudState({
    this.loading = true,
    this.known = false,
    this.failure,
    this.status = CloudStatus.off,
    this.hasBundle = false,
    this.canCover = false,
    this.plan,
    this.keepDays = 0,
    this.covering = false,
    this.coverFailure,
    this.coverFailureId = 0,
  });

  /// Asked, not answered yet.
  final bool loading;

  /// The cloud answered: [status] is what it says. Before that, or when it
  /// doesn't answer, nothing is known and the tile shows no value.
  final bool known;
  final AppFailure? failure;

  /// What records this camera, or that nothing does ([CloudStatus.off]).
  final CloudStatus status;

  /// A paid bundle is on (ADR 0118), whatever this camera does with it.
  final bool hasBundle;

  /// The bundle's switch for this camera works.
  final bool canCover;

  /// Its own plan, if it has one.
  final RecordingCamera? plan;

  /// How long its clips are kept, the longest of its streams (0: unknown).
  final int keepDays;

  /// The bundle's switch is being saved.
  final bool covering;
  final AppFailure? coverFailure;
  final int coverFailureId;

  /// The account is signed out here.
  bool get signedOut => failure?.code == RecordingErrors.signedOut;

  /// The bundle records this camera, or it is left out of it, or it waits
  /// for its hub to take it.
  bool get inBundle =>
      hasBundle &&
      (status == CloudStatus.included ||
          status == CloudStatus.leftOut ||
          (status == CloudStatus.starting && plan == null));

  /// A plan of its own, whatever state it is in.
  bool get ownPlan => !inBundle && plan != null;

  CameraCloudState copyWith({
    bool? loading,
    bool? covering,
    AppFailure? coverFailure,
  }) => CameraCloudState(
    loading: loading ?? this.loading,
    known: known,
    failure: failure,
    status: status,
    hasBundle: hasBundle,
    canCover: canCover,
    plan: plan,
    keepDays: keepDays,
    covering: covering ?? this.covering,
    coverFailure: coverFailure,
    coverFailureId: coverFailure == null ? coverFailureId : coverFailureId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    known,
    failure,
    status,
    hasBundle,
    canCover,
    plan,
    keepDays,
    covering,
    coverFailure,
    coverFailureId,
  ];
}

/// One camera's cloud recording on its page: read from the account (and the
/// hub, for a plan it hasn't taken yet), and the bundle's switch. It never
/// buys or cancels a plan: that is the plan page's.
class CameraCloudCubit extends Cubit<CameraCloudState> {
  CameraCloudCubit({
    required HubRepository hub,
    required RecordingCloud cloud,
    required this.cameraId,
    this.phoneOnly = false,
    this.checksHub = true,
    this.patience = const Duration(seconds: 8),
  }) : _hub = hub,
       _cloud = cloud,
       super(const CameraCloudState());

  final HubRepository _hub;
  final RecordingCloud _cloud;
  final String cameraId;

  /// The hub runs inside the app (ADR 0034).
  final bool phoneOnly;

  /// The cloud's plans count once the hub has them too (not in the demo).
  final bool checksHub;

  /// How long the cloud and the hub get to answer: a tile never waits for
  /// ever.
  final Duration patience;

  late Camera _camera;
  CloudRecording? _recording;

  /// Grows with each use of the switch and its answer: a read asked before
  /// that is older than what's shown.
  var _version = 0;

  /// Grows each time the account's answer is shown: the hub's slower one
  /// doesn't bring an older one back.
  var _shown = 0;

  Future<Result<T>> _within<T>(Future<Result<T>> ask) => ask.timeout(
    patience,
    onTimeout: () => const Err(AppFailure(FailureKind.offline)),
  );

  /// Read on open and again after a sheet or page closed.
  Future<void> load(Camera camera) async {
    _camera = camera;
    final version = _version;
    final (recording, plans) = await (
      _within(_hub.cloudRecording()),
      _within(_cloud.plans()),
    ).wait;
    if (isClosed) return;
    if (state.covering || version != _version) return;
    _recording = recording.valueOrNull ?? _recording;
    _shown++;
    emit(_read(plans, loading: false, covering: state.covering));
  }

  CameraCloudState _read(
    Result<RecordingEntitlement> plans, {
    required bool loading,
    required bool covering,
  }) {
    final camera = _camera;
    final ent = plans.valueOrNull;
    if (ent == null) {
      return CameraCloudState(
        loading: loading,
        failure: plans.failureOrNull,
        coverFailureId: state.coverFailureId,
      );
    }
    // The same reading the overview makes of the account's cameras.
    final rows = CloudRecordingState(
      loading: false,
      hubId: _hub.hubId,
      phoneOnly: phoneOnly,
      checksHub: checksHub,
      cameras: [camera],
      recording: _recording,
      plans: ent,
    ).rows;
    final row = rows.firstOrNull;
    final covered = ent.coveredCamera(_hub.hubId, cameraId);
    return CameraCloudState(
      loading: loading,
      known: true,
      status: row?.status ?? CloudStatus.off,
      hasBundle: ent.hasBundle,
      canCover: row?.canCover ?? false,
      plan: ent.camera(_hub.hubId, cameraId),
      keepDays: (covered?.streams ?? const []).fold(
        0,
        (most, s) => s.retentionDays > most ? s.retentionDays : most,
      ),
      covering: covering,
      coverFailureId: state.coverFailureId,
    );
  }

  /// Puts the camera in the bundle ([on]) or leaves it out; the hub asks the
  /// cloud again so it applies now.
  Future<void> cover({required bool on}) async {
    if (state.covering || !state.canCover) return;
    _version++;
    emit(state.copyWith(covering: true));
    final r = await _cloud.setCovered(_hub.hubId, cameraId, off: !on);
    _version++;
    if (isClosed) return;
    if (r case Err(:final failure)) {
      emit(state.copyWith(covering: false, coverFailure: failure));
      return;
    }
    final shown = ++_shown;
    emit(_read(r, loading: false, covering: false));
    final asked = await _hub.refreshCloudRecording();
    if (isClosed) return;
    _recording = asked.valueOrNull ?? _recording;
    // Read or switched again meanwhile: what the account says now.
    if (shown != _shown || state.covering) {
      await load(_camera);
      return;
    }
    emit(_read(r, loading: false, covering: false));
  }
}
