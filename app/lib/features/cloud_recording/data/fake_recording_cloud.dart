import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:clock/clock.dart';

class _Camera {
  _Camera(this.hubId, this.cameraId, this.name);

  final String hubId;
  final String cameraId;
  String name;

  /// Recorded and paid for now.
  PlanConfig? active;

  /// What the account asked for (null: removed).
  PlanConfig? asked;
  int askedSeq = 0;

  /// What was recorded before the plan ended.
  PlanConfig? last;
  DateTime? endedAt;
  DateTime? deleteAt;
}

/// An in-memory cloud for demo mode and tests, with the contract's rules
/// (contracts/recording.md → What a change does): the subscription's tier is
/// the budget, downgrades apply at once, upgrades and new cameras wait for a
/// tier that covers them, and a lapse ends every camera for 30 days.
class FakeRecordingCloud implements RecordingCloud {
  FakeRecordingCloud({required Clock clock, this.subscription})
    : _clock = clock;

  final Clock _clock;

  /// The account's recording subscription (null: never bought).
  RecordingSubscription? subscription;
  final _cameras = <String, _Camera>{};
  var _seq = 0;

  /// The paid cloud bundle (ADR 0118): its storage, and the cameras it
  /// covers. Null: none.
  StorageUse? bundle;
  List<CoveredCamera> covered = [];

  /// Tests: no account on the phone.
  bool signedIn = true;

  /// Tests: the cloud can't be reached.
  bool offline = false;

  /// Tests: hubs this account doesn't own.
  final Set<String> notOwned = {};

  /// Tests: the cloud has no recording (self-hosted).
  bool available = true;

  /// Every request saved (tests).
  final List<RecordingCameraRequest> saved = [];

  static String _key(String hubId, String cameraId) => '$hubId/$cameraId';

  /// Seeds a camera that already records [config] (demo, tests).
  void seed(
    String hubId,
    String cameraId,
    String name,
    PlanConfig config, {
    DateTime? endedAt,
  }) {
    final c = _cameras.putIfAbsent(
      _key(hubId, cameraId),
      () => _Camera(hubId, cameraId, name),
    )..askedSeq = ++_seq;
    if (endedAt != null) {
      c
        ..last = config
        ..endedAt = endedAt
        ..deleteAt = endedAt.add(const Duration(days: 30));
    } else {
      c
        ..active = config
        ..asked = config;
    }
  }

  /// The store confirmed [productId] (FakeRecordingPurchases).
  void subscribe(String productId) {
    subscription = RecordingSubscription(
      product: productId,
      state: PlanState.active,
      renews: true,
      expiresAt: _clock.now().toUtc().add(const Duration(days: 30)),
    );
    _reconcile();
  }

  /// The subscription moved to [state] (a lapse, a refund).
  void setState(PlanState state) {
    final s = subscription;
    if (s == null) return;
    subscription = RecordingSubscription(
      product: s.product,
      state: state,
      store: s.store,
      renews: s.renews,
      expiresAt: s.expiresAt,
    );
    _reconcile();
  }

  void _end(_Camera c, DateTime now) {
    c
      ..last = c.active ?? c.last
      ..active = null
      ..endedAt = now
      ..deleteAt = now.add(const Duration(days: 30));
  }

  void _reconcile() {
    final now = _clock.now().toUtc();
    _cameras.removeWhere(
      (_, c) =>
          c.active == null &&
          c.deleteAt != null &&
          !now.isBefore(c.deleteAt!) &&
          c.asked == null,
    );
    final sub = subscription;
    final paid = sub?.isPaid ?? false;
    final ordered = _cameras.values.toList()
      ..sort((a, b) => a.askedSeq.compareTo(b.askedSeq));
    if (!paid) {
      for (final c in ordered) {
        if (c.active != null) _end(c, now);
      }
      return;
    }
    for (final c in ordered) {
      final asked = c.asked;
      final active = c.active;
      if (asked == null && active != null) {
        _end(c, now);
      } else if (asked != null &&
          active != null &&
          asked.priceCents <= active.priceCents) {
        c.active = asked;
      }
    }
    var used = ordered.fold(0, (s, c) => s + (c.active?.priceCents ?? 0));
    for (final c in ordered) {
      final asked = c.asked;
      if (asked == null || asked == c.active) continue;
      final delta = asked.priceCents - (c.active?.priceCents ?? 0);
      if (used + delta <= sub!.budgetCents) {
        c
          ..active = asked
          ..endedAt = null
          ..deleteAt = null
          ..last = null;
        used += delta;
      }
    }
  }

  RecordingEntitlement _view() {
    final cameras = <RecordingCamera>[];
    var total = 0;
    for (final c in _cameras.values) {
      final active = c.active;
      final asked = c.asked;
      final shown = active ?? c.last ?? asked;
      if (shown == null) continue;
      final state = active != null
          ? CameraPlanState.active
          : c.endedAt != null
          ? CameraPlanState.ended
          : CameraPlanState.pending;
      final recorded =
          active ?? (state == CameraPlanState.ended ? c.last : null);
      cameras.add(
        RecordingCamera(
          hubId: c.hubId,
          cameraId: c.cameraId,
          name: c.name,
          state: state,
          streams: recorded?.streams ?? const [],
          usage: shown.usage,
          priceCents: recorded?.priceCents ?? 0,
          pending: asked != null && asked != active ? asked : null,
          endedAt: c.endedAt,
          deleteAt: c.deleteAt,
        ),
      );
      total += asked?.priceCents ?? 0;
    }
    final tier = total == 0 ? null : tierFor(total);
    return RecordingEntitlement(
      cameras: cameras,
      totalCents: total,
      product: tier == null ? null : recordingProductId(tier),
      subscription: subscription,
      storage: bundle,
      covered: covered,
    );
  }

  Result<RecordingEntitlement>? _refuse(String hubId) {
    if (offline) return const Err(AppFailure(FailureKind.offline));
    if (!available) {
      return const Err(
        AppFailure(
          FailureKind.server,
          code: RecordingErrors.unavailable,
          status: 503,
        ),
      );
    }
    if (!signedIn) {
      return const Err(
        AppFailure(FailureKind.unknown, code: RecordingErrors.signedOut),
      );
    }
    if (notOwned.contains(hubId)) {
      return const Err(
        AppFailure(
          FailureKind.forbidden,
          code: RecordingErrors.notHubOwner,
          status: 403,
        ),
      );
    }
    return null;
  }

  @override
  Future<Result<RecordingEntitlement>> plans() async {
    if (_refuse('') case final err?) return err;
    _reconcile();
    return Ok(_view());
  }

  @override
  Future<Result<RecordingEntitlement>> put(
    String hubId,
    String cameraId,
    RecordingCameraRequest request,
  ) async {
    if (_refuse(hubId) case final err?) return err;
    final quote = recordingQuote(request.streams, request.usage);
    final others = _cameras.entries
        .where((e) => e.key != _key(hubId, cameraId))
        .fold(0, (s, e) => s + (e.value.asked?.priceCents ?? 0));
    if (tierFor(others + quote.priceCents) == null) {
      return const Err(
        AppFailure(
          FailureKind.unknown,
          code: RecordingErrors.tooLarge,
          status: 409,
        ),
      );
    }
    saved.add(request);
    _cameras.putIfAbsent(
        _key(hubId, cameraId),
        () => _Camera(hubId, cameraId, request.name),
      )
      ..name = request.name
      ..asked = PlanConfig(
        streams: request.streams,
        usage: request.usage,
        priceCents: quote.priceCents,
      )
      ..askedSeq = ++_seq;
    _reconcile();
    return Ok(_view());
  }

  @override
  Future<Result<RecordingEntitlement>> remove(
    String hubId,
    String cameraId,
  ) async {
    if (_refuse(hubId) case final err?) return err;
    final c = _cameras[_key(hubId, cameraId)];
    if (c != null) {
      c.asked = null;
      if (c.active != null) {
        _end(c, _clock.now().toUtc());
      } else if (c.endedAt == null) {
        _cameras.remove(_key(hubId, cameraId));
      }
    }
    _reconcile();
    return Ok(_view());
  }

  @override
  Future<Result<RecordingEntitlement>> setCovered(
    String hubId,
    String cameraId, {
    required bool off,
  }) async {
    if (_refuse(hubId) case final err?) return err;
    if (_view().coveredCamera(hubId, cameraId) == null) {
      return const Err(AppFailure(FailureKind.notFound, status: 404));
    }
    covered = [
      for (final c in covered)
        if (c.hubId == hubId && c.cameraId == cameraId)
          CoveredCamera(
            hubId: hubId,
            cameraId: cameraId,
            name: c.name,
            state: off ? CoveredState.off : CoveredState.active,
            streams: c.streams,
          )
        else
          c,
    ];
    return Ok(_view());
  }

  /// The account's clip key (ADR 0035): null while encryption is off.
  ClipKey? clipKeyState;

  /// The sealed keyring the account keeps here (opaque to the cloud).
  ClipKeys? clipKeysState;

  /// Clip key calls, in order (tests): `put <keyId>`, `delete`, `copy`.
  final List<String> keyCalls = [];

  /// Tests: every clip key call fails with this (offline) while it's set.
  AppFailure? keyFailure;

  Result<T>? _refuseKey<T>() {
    if (_refuse('') case Err(:final failure)) return Err(failure);
    final f = keyFailure;
    return f == null ? null : Err(f);
  }

  @override
  Future<Result<ClipKey?>> clipKey() async =>
      _refuseKey<ClipKey?>() ?? Ok(clipKeyState);

  @override
  Future<Result<ClipKey>> setClipKey(ClipKeyRequest request) async {
    if (_refuseKey<ClipKey>() case final err?) return err;
    final public = DeviceIdentity.unb64(request.publicKey);
    final key = ClipKey(
      keyId: await ClipKeyPair.keyIdOf(public),
      publicKey: request.publicKey,
      setAt: _clock.now().toUtc(),
    );
    keyCalls.add('put ${key.keyId}');
    return Ok(clipKeyState = key);
  }

  @override
  Future<Result<void>> deleteClipKey() async {
    if (_refuseKey<void>() case final err?) return err;
    keyCalls.add('delete');
    clipKeyState = null;
    return const Ok(null);
  }

  @override
  Future<Result<ClipKeys?>> clipKeys() async =>
      _refuseKey<ClipKeys?>() ?? Ok(clipKeysState);

  @override
  Future<Result<void>> putClipKeys(ClipKeysRequest request) async {
    if (_refuseKey<void>() case final err?) return err;
    keyCalls.add('copy');
    clipKeysState = ClipKeys(
      sealed: request.sealed,
      codeKeyId: request.codeKeyId,
      updatedAt: _clock.now().toUtc(),
    );
    return const Ok(null);
  }

  /// A plan that records [streams] with [usage] (demo, tests).
  static PlanConfig config(List<StreamPlan> streams, CameraUsage usage) =>
      PlanConfig(
        streams: streams,
        usage: usage,
        priceCents: recordingQuote(streams, usage).priceCents,
      );
}
