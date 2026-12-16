import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/cloud_recording/domain/recording_purchases.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:collection/collection.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What saving does to the account's subscription.
enum PlanChange {
  /// The current tier already covers it.
  none,

  /// No paid subscription yet.
  subscribe,
  upgrade,
  downgrade,
}

enum PlanBuilderEffect {
  saved,

  /// Saved; the plan waits for a purchase that didn't complete.
  waitingPayment,
  removed,

  /// The paid bundle records the camera already: nothing was bought.
  included,
  tooLarge,
  notOwner,
  unavailable,
  signedOut,
  failed,
}

class PlanBuilderState extends Equatable {
  const PlanBuilderState({
    required this.cameraId,
    this.loading = true,
    this.cameraName = '',
    this.hasMain = true,
    this.hasSub = true,
    this.singleStream = false,
    this.selfUpload = false,
    this.encrypted = false,
    this.timeZone = 'UTC',
    this.usage = CameraUsage.defaults,
    this.plan,
    this.entitlement,
    this.draft = const [],
    this.busy = false,
    this.failure,
    this.cloudFailure,
    this.ownFtp,
    this.tier,
    this.effect,
    this.effectId = 0,
  });

  final String cameraId;
  final bool loading;
  final String cameraName;

  /// The camera has these streams.
  final bool hasMain;
  final bool hasSub;

  /// One stream at a time (the hub says so): a plan has one stream.
  final bool singleStream;

  /// Phone only (ADR 0034): the camera uploads itself, so no schedules
  /// (its week is in its own clock), and its clips aren't sealed.
  final bool selfUpload;

  /// Phone only: the account seals camera uploads with its key as they
  /// arrive (ADR 0035).
  final bool encrypted;

  /// The hub's, for schedules.
  final String timeZone;

  /// What the hub measured (prices come from it).
  final CameraUsage usage;

  /// This camera's plan in the account, if any.
  final RecordingCamera? plan;
  final RecordingEntitlement? entitlement;

  /// The plan on screen.
  final List<StreamPlan> draft;
  final bool busy;
  final AppFailure? failure;

  /// Why the account's plans couldn't be read (signed out, offline…).
  final AppFailure? cloudFailure;

  /// Phone only: the camera uploads to its owner's own FTP server. The
  /// camera has one FTP destination, so a plan replaces it: the screen asks
  /// first (features/ftp).
  final CameraFtp? ownFtp;

  /// The paid bundle, for its name ([bundled]).
  final CloudTier? tier;
  final PlanBuilderEffect? effect;
  final int effectId;

  /// A paid bundle records this camera (ADR 0118), or will once the hub is
  /// linked or reports it: no price, nothing to buy. A camera its own plan
  /// records keeps that plan.
  bool get bundled =>
      (entitlement?.hasBundle ?? false) &&
      plan?.state != CameraPlanState.active;

  /// Its place in the bundle: recorded, or left out. Null: its hub hasn't
  /// reported it since the bundle started.
  CoveredCamera? coveredIn(String hubId) {
    final c = bundled ? entitlement?.coveredCamera(hubId, cameraId) : null;
    return switch (c?.state) {
      CoveredState.active || CoveredState.off => c,
      _ => null,
    };
  }

  StreamPlan? stream(StreamKind k) =>
      draft.where((s) => s.stream == k).firstOrNull;

  /// This camera's price as drafted.
  Quote get quote => recordingQuote(draft, usage);

  /// The other cameras' asked prices.
  int get othersCents => (entitlement?.cameras ?? const <RecordingCamera>[])
      .where((c) => c.cameraId != cameraId)
      .fold(0, (s, c) => s + c.askedCents);

  int get totalCents => othersCents + (draft.isEmpty ? 0 : quote.priceCents);

  /// The tier the account needs with this draft.
  int? get neededCents => tierFor(totalCents);

  /// The tier paid for now.
  int? get paidCents => tierCents(entitlement?.paidProduct);

  bool get tooLarge => draft.isNotEmpty && neededCents == null;

  PlanChange get change {
    final needed = neededCents;
    final paid = paidCents;
    if (needed == null) return PlanChange.none;
    if (paid == null) return PlanChange.subscribe;
    if (needed > paid) return PlanChange.upgrade;
    if (needed < paid) return PlanChange.downgrade;
    return PlanChange.none;
  }

  /// What the account asked for this camera so far.
  List<StreamPlan> get savedStreams => plan?.askedStreams ?? const [];

  bool get dirty =>
      !const DeepCollectionEquality.unordered().equals(draft, savedStreams);

  /// A plan the account has (to update or remove).
  bool get hasPlan => plan != null && plan!.state != CameraPlanState.ended;

  bool get canSave =>
      !busy &&
      !loading &&
      draft.isNotEmpty &&
      !tooLarge &&
      (dirty || plan?.state == CameraPlanState.ended);

  /// The price rests on defaults the hub hasn't measured yet.
  bool get estimated =>
      usage.estimated.toSet().intersection(usageFieldsFor(draft)).isNotEmpty;

  /// A stream that uploads all day: the home's upload it needs, in bit/s.
  int? get allDayUploadBps {
    final allDay = draft.where((s) => s.record == RecordWhat.continuous);
    if (allDay.isEmpty) return null;
    return allDay.fold<int>(0, (s, p) => s + usage.bps(p.stream));
  }

  PlanBuilderState copyWith({
    bool? loading,
    String? cameraName,
    bool? hasMain,
    bool? hasSub,
    bool? singleStream,
    bool? encrypted,
    String? timeZone,
    CameraUsage? usage,
    RecordingCamera? plan,
    bool clearPlan = false,
    RecordingEntitlement? entitlement,
    List<StreamPlan>? draft,
    bool? busy,
    AppFailure? failure,
    AppFailure? cloudFailure,
    bool clearCloudFailure = false,
    CameraFtp? ownFtp,
    bool clearOwnFtp = false,
    CloudTier? tier,
    PlanBuilderEffect? effect,
  }) => PlanBuilderState(
    cameraId: cameraId,
    loading: loading ?? this.loading,
    cameraName: cameraName ?? this.cameraName,
    hasMain: hasMain ?? this.hasMain,
    hasSub: hasSub ?? this.hasSub,
    singleStream: singleStream ?? this.singleStream,
    selfUpload: selfUpload,
    encrypted: encrypted ?? this.encrypted,
    timeZone: timeZone ?? this.timeZone,
    usage: usage ?? this.usage,
    plan: clearPlan ? null : (plan ?? this.plan),
    entitlement: entitlement ?? this.entitlement,
    draft: draft ?? this.draft,
    busy: busy ?? this.busy,
    failure: failure ?? this.failure,
    cloudFailure: clearCloudFailure
        ? null
        : (cloudFailure ?? this.cloudFailure),
    ownFtp: clearOwnFtp ? null : (ownFtp ?? this.ownFtp),
    tier: tier ?? this.tier,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    cameraId,
    loading,
    cameraName,
    hasMain,
    hasSub,
    singleStream,
    selfUpload,
    encrypted,
    timeZone,
    usage,
    plan,
    entitlement,
    draft,
    busy,
    failure,
    cloudFailure,
    ownFtp,
    tier,
    effect,
    effectId,
  ];
}

/// The plan builder for one camera: streams, what to record and when,
/// retention per stream, with the price shown live from the hub's measured
/// bit rates (contracts/recording.md). Saving asks the cloud for the plan,
/// buys the tier the account's total needs, and makes the hub ask again.
class PlanBuilderCubit extends Cubit<PlanBuilderState> {
  PlanBuilderCubit({
    required HubRepository hub,
    required RecordingCloud cloud,
    required RecordingPurchases purchases,
    required String cameraId,
    bool selfUpload = false,
    Future<CloudTier?> Function()? tier,
    Future<AppFailure?> Function()? linkHub,
  }) : _hub = hub,
       _cloud = cloud,
       _purchases = purchases,
       _tier = tier,
       _linkHub = linkHub,
       super(PlanBuilderState(cameraId: cameraId, selfUpload: selfUpload));

  final HubRepository _hub;
  final RecordingCloud _cloud;
  final RecordingPurchases _purchases;
  final Future<CloudTier?> Function()? _tier;

  /// Phone only: links the hub inside the app to the signed-in account,
  /// which a plan needs (`null` when it worked).
  final Future<AppFailure?> Function()? _linkHub;

  /// A new stream: its event clips, a week.
  static StreamPlan fresh(StreamKind k) =>
      StreamPlan(stream: k, record: RecordWhat.events, retentionDays: 7);

  /// A new schedule: every night.
  static const nights = HoursSchedule([
    ScheduleWindow(days: Weekday.values, start: '22:00', end: '06:00'),
  ]);

  String get _cameraId => state.cameraId;

  /// This camera's place in the bundle.
  CoveredCamera? get covered => state.coveredIn(_hub.hubId);

  Future<void> load() async {
    final (camera, recording, plans, key) = await (
      _hub.camera(_cameraId),
      _hub.cloudRecording(),
      _cloud.plans(),
      // Only cameras that upload themselves are sealed with the account's
      // key (ADR 0035); a hub seals its own.
      state.selfUpload
          ? _cloud.clipKey()
          : Future.value(const Ok<ClipKey?>(null)),
    ).wait;
    if (isClosed) return;
    final cam = camera.valueOrNull;
    // Phone only: the camera's one FTP destination, if its owner uses it.
    CameraFtp? ownFtp;
    if (state.selfUpload && (cam?.capabilities.cameraFtp ?? false)) {
      final ftp = (await _hub.cameraFtp(_cameraId)).valueOrNull;
      if (isClosed) return;
      if (ftp != null && ftp.active && !ftp.cloudRecording) ownFtp = ftp;
    }
    final hubCam = recording.valueOrNull?.camera(_cameraId);
    final ent = plans.valueOrNull;
    final plan = ent?.camera(_hub.hubId, _cameraId);
    final tier = ent?.hasBundle ?? false ? await _tier?.call() : null;
    if (isClosed) return;
    final hasMain = cam?.streams.any((s) => s.id == 'main') ?? true;
    final hasSub = cam?.streams.any((s) => s.id == 'sub') ?? true;
    final asked = plan?.askedStreams ?? const <StreamPlan>[];
    final draft = asked.isNotEmpty
        ? asked
        : [fresh(hasSub ? StreamKind.sub : StreamKind.main)];
    emit(
      state.copyWith(
        loading: false,
        cameraName: cam?.name ?? plan?.name ?? '',
        hasMain: hasMain,
        hasSub: hasSub,
        singleStream: hubCam?.singleStream ?? false,
        encrypted: key.valueOrNull != null,
        timeZone: recording.valueOrNull?.timeZone,
        usage: hubCam?.usage ?? plan?.usage ?? CameraUsage.defaults,
        plan: plan,
        clearPlan: plan == null,
        entitlement: ent,
        draft: draft,
        failure: camera.failureOrNull ?? recording.failureOrNull,
        cloudFailure: plans.failureOrNull,
        clearCloudFailure: plans.isOk,
        ownFtp: ownFtp,
        clearOwnFtp: ownFtp == null,
        tier: tier,
      ),
    );
  }

  void _edit(List<StreamPlan> Function(List<StreamPlan> d) change) {
    if (state.busy || state.loading) return;
    final next = change(state.draft)
      // HD first, as the screen shows them.
      ..sort((a, b) => a.stream.index.compareTo(b.stream.index));
    emit(state.copyWith(draft: next));
  }

  /// Turns a stream on or off. A single-stream camera swaps its one stream;
  /// the last stream can't go (removing the plan is [remove]).
  void setStream(StreamKind k, {required bool on}) => _edit((d) {
    final has = d.any((s) => s.stream == k);
    if (on == has) return [...d];
    if (!on) {
      return d.length > 1 ? d.where((s) => s.stream != k).toList() : [...d];
    }
    final copy = d.isEmpty ? null : d.first;
    final added = copy == null
        ? fresh(k)
        : StreamPlan(
            stream: k,
            record: copy.record,
            retentionDays: copy.retentionDays,
            schedule: copy.schedule,
          );
    return state.singleStream ? [added] : [...d, added];
  });

  StreamPlan Function(StreamPlan) _on(
    StreamKind k,
    StreamPlan Function(StreamPlan) f,
  ) =>
      (s) => s.stream == k ? f(s) : s;

  void setRecord(StreamKind k, RecordWhat what) => _edit(
    (d) => d
        .map(
          _on(
            k,
            (s) => what == RecordWhat.schedule
                ? s.copyWith(record: what, schedule: s.schedule ?? nights)
                : s.copyWith(record: what, clearSchedule: true),
          ),
        )
        .toList(),
  );

  void setSchedule(StreamKind k, RecordSchedule schedule) => _edit(
    (d) => d
        .map(
          _on(
            k,
            (s) => s.copyWith(record: RecordWhat.schedule, schedule: schedule),
          ),
        )
        .toList(),
  );

  void setRetention(StreamKind k, int days) {
    if (!StreamPlan.retentions.contains(days)) return;
    _edit(
      (d) => d.map(_on(k, (s) => s.copyWith(retentionDays: days))).toList(),
    );
  }

  PlanBuilderEffect _effectFor(AppFailure f) => switch (f.code) {
    RecordingErrors.notHubOwner => PlanBuilderEffect.notOwner,
    RecordingErrors.tooLarge => PlanBuilderEffect.tooLarge,
    RecordingErrors.unavailable => PlanBuilderEffect.unavailable,
    RecordingErrors.signedOut => PlanBuilderEffect.signedOut,
    _ => PlanBuilderEffect.failed,
  };

  /// Asks the cloud for the drafted plan, buys the tier the account's total
  /// needs when it changed, then makes the hub ask the cloud again.
  /// [replaceFtp]: the owner agreed the plan takes the camera's FTP from
  /// their own server ([PlanBuilderState.ownFtp]); it's turned off first.
  /// Without it, a camera on its owner's FTP isn't saved.
  Future<void> save({bool replaceFtp = false}) async {
    if (state.tooLarge) {
      emit(state.copyWith(effect: PlanBuilderEffect.tooLarge));
      return;
    }
    if (!state.canSave) return;
    final own = state.ownFtp;
    if (own != null && !replaceFtp) return;
    emit(state.copyWith(busy: true));
    // The account as it is now: a bundle bought since (or plans that
    // couldn't be read) must never end in a second charge.
    final now = await _cloud.plans();
    if (isClosed) return;
    switch (now) {
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            failure: failure,
            effect: _effectFor(failure),
          ),
        );
        return;
      case Ok(:final value):
        final tier = value.hasBundle ? await _tier?.call() : null;
        if (isClosed) return;
        emit(state.copyWith(entitlement: value, tier: tier));
        if (state.bundled) {
          emit(state.copyWith(busy: false, effect: PlanBuilderEffect.included));
          return;
        }
    }
    if (own != null) {
      final off = await _hub.setCameraFtp(
        _cameraId,
        CameraFtpPatch(revision: own.revision, enabled: false),
      );
      if (isClosed) return;
      if (off case Err(:final failure)) {
        emit(
          state.copyWith(
            busy: false,
            failure: failure,
            effect: PlanBuilderEffect.failed,
          ),
        );
        return;
      }
      emit(state.copyWith(clearOwnFtp: true));
    }
    final request = RecordingCameraRequest(
      name: state.cameraName,
      streams: state.draft,
      usage: state.usage,
    );
    var r = await _cloud.put(_hub.hubId, _cameraId, request);
    if (isClosed) return;
    // Phone only: the hub inside the app isn't the account's yet. Link it,
    // then ask once more.
    if (r case Err(:final failure)
        when failure.code == RecordingErrors.notHubOwner && _linkHub != null) {
      final linkFailure = await _linkHub();
      if (isClosed) return;
      r = linkFailure == null
          ? await _cloud.put(_hub.hubId, _cameraId, request)
          : Err(linkFailure);
      if (isClosed) return;
    }
    switch (r) {
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            failure: failure,
            effect: _effectFor(failure),
          ),
        );
      case Ok(:final value):
        final completed = await _buy(value);
        if (isClosed) return;
        await _settle(
          completed
              ? PlanBuilderEffect.saved
              : PlanBuilderEffect.waitingPayment,
        );
    }
  }

  /// Leaves this camera out of the bundle, or puts it back ([on]).
  Future<void> cover({required bool on}) async {
    if (state.busy || covered == null) return;
    emit(state.copyWith(busy: true));
    final r = await _cloud.setCovered(_hub.hubId, _cameraId, off: !on);
    if (isClosed) return;
    switch (r) {
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            failure: failure,
            effect: _effectFor(failure),
          ),
        );
      case Ok(:final value):
        emit(state.copyWith(busy: false, entitlement: value));
        await _hub.refreshCloudRecording();
    }
  }

  /// Buys the entitlement's product when the account doesn't pay for it yet (an
  /// upgrade, a downgrade or the first purchase). True when nothing waits.
  Future<bool> _buy(RecordingEntitlement ent) async {
    final product = ent.product;
    if (product == null || product == ent.paidProduct) return true;
    final bought = await _purchases.switchTo(product);
    return bought.valueOrNull?.completed ?? false;
  }

  /// The hub asks the cloud now; the plans are read again.
  Future<void> _settle(PlanBuilderEffect effect) async {
    await _hub.refreshCloudRecording();
    if (isClosed) return;
    final plans = await _cloud.plans();
    if (isClosed) return;
    final ent = plans.valueOrNull ?? state.entitlement;
    final plan = ent?.camera(_hub.hubId, _cameraId);
    emit(
      state.copyWith(
        busy: false,
        entitlement: ent,
        plan: plan,
        clearPlan: plan == null,
        draft: plan == null || plan.askedStreams.isEmpty
            ? state.draft
            : plan.askedStreams,
        effect: plan?.state == CameraPlanState.pending
            ? PlanBuilderEffect.waitingPayment
            : effect,
      ),
    );
  }

  /// Ends this camera's plan (clips stay 30 days); a smaller total moves
  /// the subscription down a tier.
  Future<void> remove() async {
    if (state.busy || state.plan == null) return;
    emit(state.copyWith(busy: true));
    final r = await _cloud.remove(_hub.hubId, _cameraId);
    if (isClosed) return;
    switch (r) {
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            failure: failure,
            effect: _effectFor(failure),
          ),
        );
      case Ok(:final value):
        if (value.product != null) await _buy(value);
        if (isClosed) return;
        await _settle(PlanBuilderEffect.removed);
    }
  }
}
