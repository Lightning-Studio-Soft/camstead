import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/cloud_recording/domain/recording_purchases.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// A camera's cloud recording, as the overview says it.
enum CloudStatus {
  /// No plan.
  off,

  /// Uploading, paid for.
  active,

  /// Asked for, waiting for payment.
  pending,

  /// Ended: no uploads, clips stay until [CloudCameraRow.deleteAt].
  ended,

  /// The paid cloud bundle records it: no price of its own.
  included,

  /// Left out of the bundle by the owner.
  leftOut,

  /// The plan covers it and its hub hasn't taken the plan yet, or hasn't
  /// told the cloud about the camera: not recorded so far.
  starting,
}

class CloudCameraRow extends Equatable {
  const CloudCameraRow({
    required this.cameraId,
    required this.name,
    required this.status,
    this.priceCents = 0,
    this.changePending = false,
    this.deleteAt,
    this.uploadingNow = false,
    this.needsHub = false,
    this.selfUpload = false,
    this.covered = false,
  });

  final String cameraId;
  final String name;
  final CloudStatus status;

  /// What it costs a month (active).
  final int priceCents;

  /// An active camera with a change waiting for payment.
  final bool changePending;
  final DateTime? deleteAt;

  /// The hub is writing a segment now.
  final bool uploadingNow;

  /// Phone only, and this camera can't upload itself: a hub records it.
  final bool needsHub;

  /// The camera uploads its own video (Phone only, ADR 0034).
  final bool selfUpload;

  /// The cloud lists it under the bundle, recorded or left out.
  final bool covered;

  /// Has clips in the cloud to look at.
  bool get hasClips =>
      status == CloudStatus.active ||
      status == CloudStatus.ended ||
      status == CloudStatus.included ||
      status == CloudStatus.leftOut;

  /// Has the bundle's switch (Phone only: a camera that can't upload itself
  /// needs a hub first).
  bool get canCover => !needsHub && covered;

  @override
  List<Object?> get props => [
    cameraId,
    name,
    status,
    priceCents,
    changePending,
    deleteAt,
    uploadingNow,
    needsHub,
    selfUpload,
    covered,
  ];
}

class CloudRecordingState extends Equatable {
  const CloudRecordingState({
    this.loading = true,
    this.hubId = '',
    this.phoneOnly = false,
    this.checksHub = true,
    this.late = false,
    this.cameras = const [],
    this.recording,
    this.plans,
    this.hubFailure,
    this.cloudFailure,
    this.refreshing = false,
    this.tier,
    this.covering,
    this.coverFailure,
    this.coverFailureId = 0,
  });

  final bool loading;
  final String hubId;

  /// The hub runs inside the app (ADR 0034): cameras that can upload
  /// themselves have plans, the others need a hub.
  final bool phoneOnly;

  /// The cloud's plans count once the hub has them too (not in the demo,
  /// whose cloud and hub never meet).
  final bool checksHub;

  /// The hub was asked, and still doesn't have the plan: offer Retry.
  final bool late;

  /// The hub's cameras (names, in its order).
  final List<Camera> cameras;

  /// `GET /v1/cloud-recording`.
  final CloudRecording? recording;

  /// The account's plans (`GET /v1/recording`).
  final RecordingEntitlement? plans;
  final AppFailure? hubFailure;
  final AppFailure? cloudFailure;
  final bool refreshing;

  /// Which bundle ([RecordingEntitlement.hasBundle]), for its name; null
  /// when it couldn't be read.
  final CloudTier? tier;

  /// The camera whose bundle switch is being saved.
  final String? covering;
  final AppFailure? coverFailure;
  final int coverFailureId;

  /// A paid bundle records every camera of the account's hubs.
  bool get hasBundle => plans?.hasBundle ?? false;

  bool get signedOut => cloudFailure?.code == RecordingErrors.signedOut;

  /// Neither the hub's helper nor the cloud offers it. The helper must have
  /// said so (`checkedAt`): an ask it refused (a 401 right after linking or
  /// turning Away on, in `lastError`) is no answer.
  bool get unavailable =>
      (recording?.available == false && recording?.checkedAt != null) ||
      cloudFailure?.code == RecordingErrors.unavailable;

  /// One row per camera of this hub: the account's plan when there is one,
  /// else what the hub says.
  List<CloudCameraRow> get rows => [
    for (final c in cameras)
      if (_bundled(c) case final row?)
        row
      else if (recording?.camera(c.id) case final hubCam?)
        _row(
          c,
          hubCam,
          plans?.camera(hubId, c.id),
          phoneOnly: phoneOnly,
          hubLacks: _hubLacks(c.id),
        )
      else if (plans?.camera(hubId, c.id) case final plan?)
        _row(c, null, plan, phoneOnly: phoneOnly, hubLacks: false),
  ];

  /// The hub answered, and doesn't record this camera to the cloud. False
  /// while it can't be reached: nobody knows.
  bool _hubLacks(String cameraId) =>
      checksHub &&
      recording != null &&
      recording!.camera(cameraId)?.state != CloudCameraState.active;

  /// Cameras whose plan the hub doesn't have yet.
  bool get waiting => rows.any(_waits);

  static bool _waits(CloudCameraRow r) =>
      r.status == CloudStatus.starting && !r.needsHub;

  /// The cloud and the hub disagree about a camera's plan, either way: the
  /// hub has to ask the cloud again.
  bool get outOfStep {
    if (!checksHub || recording == null || plans == null) return false;
    return waiting ||
        rows.any(
          (r) =>
              (r.status == CloudStatus.off ||
                  r.status == CloudStatus.leftOut ||
                  r.status == CloudStatus.ended) &&
              recording!.camera(r.cameraId)?.state == CloudCameraState.active,
        );
  }

  /// A camera the bundle records (null: its own plan does, or no bundle).
  CloudCameraRow? _bundled(Camera c) {
    if (!hasBundle ||
        plans?.camera(hubId, c.id)?.state == CameraPlanState.active) {
      return null;
    }
    final hub = recording?.camera(c.id);
    final covered = plans?.coveredCamera(hubId, c.id)?.state;
    return CloudCameraRow(
      cameraId: c.id,
      name: c.name,
      status: switch (covered) {
        CoveredState.active when !_hubLacks(c.id) => CloudStatus.included,
        CoveredState.off => CloudStatus.leftOut,
        _ => CloudStatus.starting,
      },
      covered: covered == CoveredState.active || covered == CoveredState.off,
      uploadingNow: hub?.recording.isNotEmpty ?? false,
      needsHub: phoneOnly && !c.capabilities.selfUpload,
      selfUpload: hub?.selfUpload ?? false,
    );
  }

  static CloudCameraRow _row(
    Camera c,
    CloudRecordingCamera? hub,
    RecordingCamera? plan, {
    required bool phoneOnly,
    required bool hubLacks,
  }) {
    final uploading = hub?.recording.isNotEmpty ?? false;
    final needsHub = phoneOnly && !c.capabilities.selfUpload;
    final selfUpload = hub?.selfUpload ?? false;
    if (plan != null) {
      return CloudCameraRow(
        cameraId: c.id,
        name: c.name,
        status: switch (plan.state) {
          CameraPlanState.active when hubLacks => CloudStatus.starting,
          CameraPlanState.active => CloudStatus.active,
          CameraPlanState.pending => CloudStatus.pending,
          CameraPlanState.ended => CloudStatus.ended,
        },
        priceCents: plan.state == CameraPlanState.pending
            ? plan.pending?.priceCents ?? 0
            : plan.priceCents,
        changePending:
            plan.state == CameraPlanState.active && plan.pending != null,
        deleteAt: plan.deleteAt,
        uploadingNow: uploading,
        needsHub: needsHub,
        selfUpload: selfUpload,
      );
    }
    return CloudCameraRow(
      cameraId: c.id,
      name: c.name,
      status: switch (hub?.state) {
        CloudCameraState.active => CloudStatus.active,
        CloudCameraState.ended => CloudStatus.ended,
        _ => CloudStatus.off,
      },
      deleteAt: hub?.deleteAt,
      uploadingNow: uploading,
      needsHub: needsHub,
      selfUpload: selfUpload,
    );
  }

  /// Cameras with a plan of their own: recorded, or waiting for payment or
  /// for the hub.
  int get planned => rows
      .where(
        (r) =>
            r.status == CloudStatus.active ||
            r.status == CloudStatus.pending ||
            r.status == CloudStatus.starting,
      )
      .length;

  /// The hub said what it records, so [recorded] is known.
  bool get hubKnown => !checksHub || recording != null;

  /// Cameras recorded now, by the bundle or a plan of their own.
  int get recorded => rows
      .where(
        (r) =>
            !r.needsHub &&
            (r.status == CloudStatus.included ||
                r.status == CloudStatus.active),
      )
      .length;

  /// The tier paid for now, in cents.
  int? get paidCents => tierCents(plans?.paidProduct);

  CloudRecordingState copyWith({
    bool? loading,
    String? hubId,
    bool? phoneOnly,
    bool? late,
    List<Camera>? cameras,
    CloudRecording? recording,
    RecordingEntitlement? plans,
    AppFailure? hubFailure,
    AppFailure? cloudFailure,
    bool clearFailures = false,
    bool? refreshing,
    CloudTier? tier,
    String? covering,
    AppFailure? coverFailure,
  }) => CloudRecordingState(
    loading: loading ?? this.loading,
    hubId: hubId ?? this.hubId,
    phoneOnly: phoneOnly ?? this.phoneOnly,
    checksHub: checksHub,
    late: late ?? this.late,
    cameras: cameras ?? this.cameras,
    recording: recording ?? this.recording,
    plans: plans ?? this.plans,
    hubFailure: clearFailures ? null : (hubFailure ?? this.hubFailure),
    cloudFailure: clearFailures ? null : (cloudFailure ?? this.cloudFailure),
    refreshing: refreshing ?? this.refreshing,
    tier: tier ?? this.tier,
    covering: covering,
    coverFailure: coverFailure,
    coverFailureId: coverFailure == null ? coverFailureId : coverFailureId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    hubId,
    phoneOnly,
    checksHub,
    late,
    cameras,
    recording,
    plans,
    hubFailure,
    cloudFailure,
    refreshing,
    tier,
    covering,
    coverFailure,
    coverFailureId,
  ];
}

/// Settings → Cloud recording (owner): every camera's plan, the account's
/// total and tier, and what happens when a plan ends.
class CloudRecordingCubit extends Cubit<CloudRecordingState> {
  CloudRecordingCubit({
    required HubRepository hub,
    required RecordingCloud cloud,
    required RecordingPurchases purchases,
    Future<CloudTier?> Function()? tier,
    bool phoneOnly = false,
    bool checksHub = true,
    List<Duration>? looks,
  }) : _hub = hub,
       _cloud = cloud,
       _purchases = purchases,
       _tier = tier,
       _looks = looks ?? _defaultLooks,
       super(
         CloudRecordingState(
           hubId: hub.hubId,
           phoneOnly: phoneOnly,
           checksHub: checksHub,
         ),
       );

  final HubRepository _hub;
  final RecordingCloud _cloud;
  final RecordingPurchases _purchases;

  /// The account's paid bundle, for its name.
  final Future<CloudTier?> Function()? _tier;

  /// Looks at the hub again after it was asked and still lacks the plan,
  /// before the page offers Retry.
  final List<Duration> _looks;
  static const _defaultLooks = [
    Duration(seconds: 2),
    Duration(seconds: 3),
    Duration(seconds: 5),
    Duration(seconds: 10),
  ];

  /// One follow-up at a time; a new one stops the last.
  int _follow = 0;
  Timer? _look;

  Future<void> load() async {
    await _read();
    if (!isClosed && state.outOfStep) unawaited(_catchUp());
  }

  /// The hub and the cloud disagree: the hub asks the cloud once, then its
  /// answer is looked at again for a while ([CloudRecordingState.late]
  /// after that).
  Future<void> _catchUp() async {
    final me = ++_follow;
    bool over() => isClosed || me != _follow;
    _look?.cancel();
    if (state.late) emit(state.copyWith(late: false));
    final asked = await _hub.refreshCloudRecording();
    if (over()) return;
    emit(state.copyWith(recording: asked.valueOrNull));
    for (final wait in _looks) {
      // The cloud lists a camera once its hub told it about it.
      if (state.outOfStep) await _read();
      if (over() || !state.outOfStep) return;
      final next = Completer<void>();
      _look = Timer(wait, next.complete);
      await next.future;
      if (over()) return;
    }
    await _read();
    if (!over() && state.outOfStep) emit(state.copyWith(late: true));
  }

  /// Retry: the hub is asked again.
  Future<void> retry() => _catchUp();

  @override
  Future<void> close() {
    _look?.cancel();
    return super.close();
  }

  Future<void> _read() async {
    final (cameras, recording, plans) = await (
      _hub.cameras(),
      _hub.cloudRecording(),
      _cloud.plans(),
    ).wait;
    final tier = plans.valueOrNull?.hasBundle ?? false
        ? await _tier?.call() ?? state.tier
        : null;
    if (isClosed) return;
    emit(
      CloudRecordingState(
        loading: false,
        hubId: _hub.hubId,
        phoneOnly: state.phoneOnly,
        checksHub: state.checksHub,
        late: state.late,
        cameras: cameras.valueOrNull ?? state.cameras,
        recording: recording.valueOrNull ?? state.recording,
        plans: plans.valueOrNull ?? state.plans,
        hubFailure: recording.failureOrNull ?? cameras.failureOrNull,
        cloudFailure: plans.failureOrNull,
        tier: tier,
        coverFailureId: state.coverFailureId,
      ),
    );
  }

  /// The hub asks the cloud now, then everything is read again.
  Future<void> refresh() async {
    if (state.refreshing) return;
    emit(state.copyWith(refreshing: true));
    await _hub.refreshCloudRecording();
    if (isClosed) return;
    await load();
    if (!isClosed) emit(state.copyWith(refreshing: false));
  }

  /// Leaves a camera out of the bundle, or puts it back ([on]); the hub
  /// asks the cloud again so it applies now.
  Future<void> cover(String cameraId, {required bool on}) async {
    if (state.covering != null) return;
    emit(state.copyWith(covering: cameraId));
    final r = await _cloud.setCovered(_hub.hubId, cameraId, off: !on);
    if (isClosed) return;
    emit(state.copyWith(plans: r.valueOrNull, coverFailure: r.failureOrNull));
    if (!r.isOk) return;
    final asked = await _hub.refreshCloudRecording();
    if (isClosed) return;
    emit(state.copyWith(recording: asked.valueOrNull));
    if (state.outOfStep) unawaited(_catchUp());
  }

  /// The store's subscription settings (cancel).
  Future<void> manage() => _purchases.manage();
}
