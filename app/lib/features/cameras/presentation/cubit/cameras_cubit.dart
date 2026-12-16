import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/domain/camera_organizer.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_passwords_cubit.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum CamerasStatus { loading, ready, failed }

/// One-shot UI effects (toasts).
enum CamerasEffect { modeFailed }

class CamerasState extends Equatable {
  const CamerasState({
    this.status = CamerasStatus.loading,
    this.hub,
    this.cameras = const [],
    this.groups = const [],
    this.accessFrom,
    this.snapshots = const {},
    this.snapshotAt = const {},
    this.mode,
    this.alerts,
    this.link = HubLink.connecting,
    this.failure,
    this.fromCache = false,
    this.network = PhoneNetwork.wifi,
    this.phoneOnly = false,
    this.effect,
    this.effectId = 0,
  });

  final CamerasStatus status;
  final HubInfo? hub;
  final List<Camera> cameras;

  /// Camera groups in the owner's order: sections of the grid.
  final List<Group> groups;

  /// A guest outside their hours: when access starts again.
  final DateTime? accessFrom;

  /// Latest JPEG per camera id.
  final Map<String, Uint8List> snapshots;
  final Map<String, DateTime> snapshotAt;
  final ModeState? mode;

  /// What each camera alerts this phone about; null until the hub answers.
  final NotificationSettings? alerts;

  /// How many cameras would alert this phone at [now] with the home in [m]
  /// (snoozed ones don't). Null while unknown, and with an older hub, which
  /// has no choice a mode. Phone only: none at Home.
  int? alerting(HubMode m, DateTime now) =>
      _alerting((a) => a.ready(m, now), m)?.length;

  /// What this phone picked for [m], whatever is snoozed now: how many of the
  /// cameras alert it, and the one when it's alone. Null as [alerting].
  ({int on, int of, String? only})? alertsIn(HubMode m) {
    final on = _alerting((a) => a.on(m).isNotEmpty, m);
    if (on == null) return null;
    return (
      on: on.length,
      of: cameras.length,
      only: on.length == 1 ? on.single.name : null,
    );
  }

  List<Camera>? _alerting(bool Function(CameraAlerts a) test, HubMode m) {
    final settings = alerts;
    if (settings == null || !settings.perMode) return null;
    if (phoneOnly && m == HubMode.home) return const [];
    return [
      for (final c in cameras)
        if (test(settings.alertsFor(c))) c,
    ];
  }

  final HubLink link;
  final AppFailure? failure;

  /// Showing the cached list; the hub hasn't answered yet.
  final bool fromCache;

  /// What the phone is on (ADR 0048).
  final PhoneNetwork network;

  /// The hub is this phone's own ("Phone only"): it reaches the cameras
  /// only on the home network.
  final bool phoneOnly;
  final CamerasEffect? effect;
  final int effectId;

  /// Phone only, and no camera answers: the phone is most likely away
  /// from the home's Wi-Fi (ADR 0048). Off Wi-Fi it's certain, so cameras
  /// still trying count too; on a Wi-Fi, only once every one is offline
  /// (getting home, they show as connecting at once).
  bool get away {
    if (!phoneOnly || link != HubLink.online || cameras.isEmpty) return false;
    final offWifi = network.offHomeNetwork;
    return cameras.every(
      (c) =>
          c.status == CameraStatus.offline ||
          (offWifi && c.status == CameraStatus.connecting),
    );
  }

  CamerasState copyWith({
    CamerasStatus? status,
    HubInfo? hub,
    List<Camera>? cameras,
    List<Group>? groups,
    DateTime? accessFrom,
    bool clearAccessFrom = false,
    Map<String, Uint8List>? snapshots,
    Map<String, DateTime>? snapshotAt,
    ModeState? mode,
    NotificationSettings? alerts,
    HubLink? link,
    AppFailure? failure,
    bool clearFailure = false,
    bool? fromCache,
    PhoneNetwork? network,
    bool? phoneOnly,
  }) => CamerasState(
    status: status ?? this.status,
    hub: hub ?? this.hub,
    cameras: cameras ?? this.cameras,
    groups: groups ?? this.groups,
    accessFrom: clearAccessFrom ? null : accessFrom ?? this.accessFrom,
    snapshots: snapshots ?? this.snapshots,
    snapshotAt: snapshotAt ?? this.snapshotAt,
    mode: mode ?? this.mode,
    alerts: alerts ?? this.alerts,
    link: link ?? this.link,
    failure: clearFailure ? null : (failure ?? this.failure),
    fromCache: fromCache ?? this.fromCache,
    network: network ?? this.network,
    phoneOnly: phoneOnly ?? this.phoneOnly,
    effect: effect,
    effectId: effectId,
  );

  CamerasState withEffect(CamerasEffect e) => CamerasState(
    status: status,
    hub: hub,
    cameras: cameras,
    groups: groups,
    accessFrom: accessFrom,
    snapshots: snapshots,
    snapshotAt: snapshotAt,
    mode: mode,
    link: link,
    failure: failure,
    fromCache: fromCache,
    network: network,
    phoneOnly: phoneOnly,
    effect: e,
    effectId: effectId + 1,
  );

  @override
  List<Object?> get props => [
    status,
    hub,
    cameras,
    groups,
    accessFrom,
    snapshots.keys.toList(),
    snapshotAt,
    mode,
    alerts,
    link,
    failure,
    fromCache,
    network,
    phoneOnly,
    effect,
    effectId,
  ];
}

/// The Cameras tab: hub, camera list (cached first), Home/Away, snapshots
/// refreshed every [snapshotEvery] while visible, and live updates.
class CamerasCubit extends Cubit<CamerasState> {
  CamerasCubit({
    required HubRepository hub,
    required CameraCache cache,
    required Clock clock,
    this.snapshotEvery = const Duration(seconds: 10),
    ValueListenable<PhoneNetwork>? network,
    bool Function()? phoneOnly,
  }) : _hub = hub,
       _cache = cache,
       _clock = clock,
       _network = network,
       _phoneOnly = phoneOnly ?? _never,
       super(
         CamerasState(
           link: hub.link,
           network: network?.value ?? PhoneNetwork.wifi,
           phoneOnly: (phoneOnly ?? _never)(),
         ),
       ) {
    _network?.addListener(_networkChanged);
  }

  static bool _never() => false;

  final HubRepository _hub;

  /// The hub these cameras are on.
  HubRepository get hub => _hub;
  final CameraCache _cache;
  final Clock _clock;
  final Duration snapshotEvery;

  /// The phone's network (ADR 0048), when watched.
  final ValueListenable<PhoneNetwork>? _network;

  /// Whether the active hub is this phone's own; asked again on each
  /// refresh (Use as hub can change it).
  final bool Function() _phoneOnly;

  void _networkChanged() {
    final n = _network?.value;
    if (isClosed || n == null) return;
    emit(state.copyWith(network: n, phoneOnly: _phoneOnly()));
  }

  StreamSubscription<HubUpdate>? _sub;
  Timer? _timer;
  var _visible = true;
  var _refreshing = false;

  /// A refresh asked for while one runs (after a rename, say) runs once
  /// that one ends, so the change shows instead of being dropped.
  var _refreshAgain = false;

  HubRole get role => _hub.role;
  bool get isDemo => _hub.isDemo;

  /// Live view isn't off for this phone (ADR 0042): the live grid shows.
  bool get canWatch => _hub.permissions.live;

  /// Live view isn't off on this camera for this phone (ADR 0046).
  bool canWatchCamera(String id) => _hub.permissionsOn(id).live;

  /// The hub these cameras are on.
  String get hubId => _hub.hubId;

  /// Cameras the hub can't sign in to (owners and admins give their
  /// passwords again; ADR 0044).
  /// A Ring camera signs in to Ring again from its settings instead (ADR
  /// 0061): Ring sends a code.
  List<Camera> get wantPasswords => role.manages
      ? state.cameras
            .where((c) => c.wantsPassword && c.signInMaker == null)
            .toList()
      : [];

  /// The passwords sheet's cubit, for [wantPasswords] as they are now.
  CameraPasswordsCubit passwords() =>
      CameraPasswordsCubit(hub: _hub, cameras: wantPasswords);

  /// RTSPS cameras showing a new certificate (ADR 0055): the owner decides.
  List<Camera> get certificatesChanged => role == HubRole.owner
      ? state.cameras.where((c) => c.certificateChanged != null).toList()
      : [];

  /// The owner trusts [camera]'s new certificate (the one it offered when
  /// it was shown). The hub answers with the camera, and every other camera
  /// behind the same server comes as an update.
  Future<Result<Camera>> acceptCertificate(Camera camera) async {
    final offered = camera.certificateChanged?.offered;
    if (offered == null) return Ok(camera);
    final result = await _hub.acceptCertificate(camera.id, offered);
    if (isClosed) return result;
    if (result case Ok(:final value)) {
      emit(
        state.copyWith(
          cameras: [
            for (final c in state.cameras)
              if (c.id == value.id) value else c,
          ],
        ),
      );
    }
    return result;
  }

  Future<void> start() async {
    _sub ??= _hub.updates.listen(_onUpdate);
    final cached = await _cache.read(_hub.hubId);
    if (isClosed) return;
    if (cached.isNotEmpty && state.cameras.isEmpty) {
      emit(
        state.copyWith(
          status: CamerasStatus.ready,
          cameras: cached,
          fromCache: true,
        ),
      );
    }
    await refresh();
    _schedule();
  }

  void _schedule() {
    _timer?.cancel();
    if (!_visible || isClosed) return;
    _timer = Timer.periodic(
      snapshotEvery,
      (_) => unawaited(refreshSnapshots()),
    );
  }

  /// Pauses snapshot polling while the app is in the background.
  void setVisible({required bool visible}) {
    if (visible == _visible) return;
    _visible = visible;
    if (visible) {
      _hub.nudge();
      unawaited(refreshAlerts());
      unawaited(refreshSnapshots());
    }
    _schedule();
  }

  Future<void> refresh() async {
    if (_refreshing) {
      _refreshAgain = true;
      return;
    }
    _refreshing = true;
    try {
      final hubF = _hub.hub();
      final camerasF = _hub.cameras();
      // Viewers and guests can't see Home/Away (the hub answers 403).
      final modeF = _hub.role.controls ? _hub.mode() : null;
      final groupsF = _hub.groups();
      unawaited(refreshAlerts());
      final hub = await hubF;
      final cameras = await camerasF;
      final mode = await modeF;
      final groups = await groupsF;
      if (isClosed) return;
      switch (cameras) {
        case Ok(:final value):
          emit(
            state.copyWith(
              status: CamerasStatus.ready,
              hub: hub.valueOrNull,
              cameras: value,
              groups: groups.valueOrNull,
              mode: mode?.valueOrNull,
              link: _hub.link,
              fromCache: false,
              clearFailure: true,
              clearAccessFrom: true,
              phoneOnly: _phoneOnly(),
            ),
          );
          unawaited(_cache.write(_hub.hubId, value));
        case Err(:final failure) when failure.kind == FailureKind.outsideHours:
          // A guest outside their hours: nothing to show until they start.
          final me = (await _hub.currentDevice()).valueOrNull;
          if (isClosed) return;
          emit(
            CamerasState(
              status: CamerasStatus.failed,
              hub: hub.valueOrNull,
              link: _hub.link,
              failure: failure,
              accessFrom: me?.accessFrom,
              network: state.network,
              phoneOnly: state.phoneOnly,
              effectId: state.effectId,
            ),
          );
          unawaited(_cache.write(_hub.hubId, const []));
          return;
        case Err(:final failure):
          emit(
            state.copyWith(
              status: state.cameras.isEmpty
                  ? CamerasStatus.failed
                  : CamerasStatus.ready,
              hub: hub.valueOrNull,
              mode: mode?.valueOrNull,
              link: _hub.link,
              failure: failure,
            ),
          );
      }
      await refreshSnapshots();
    } finally {
      _refreshing = false;
      if (_refreshAgain && !isClosed) {
        _refreshAgain = false;
        unawaited(refresh());
      }
    }
  }

  /// What alerts this phone, for the status line and Home and Away's words.
  Future<void> refreshAlerts() async {
    final r = await _hub.notificationSettings();
    if (isClosed) return;
    if (r.valueOrNull case final alerts?) emit(state.copyWith(alerts: alerts));
  }

  /// Fetches a new picture for every online camera that has one (and whose
  /// live view this phone may see: the picture now is live, ADR 0046).
  Future<void> refreshSnapshots() async {
    final targets = state.cameras.where(
      (c) =>
          c.isOnline &&
          c.capabilities.snapshot &&
          _hub.permissionsOn(c.id).live,
    );
    await Future.wait([for (final c in targets) _snapshot(c.id)]);
  }

  Future<void> _snapshot(String id) async {
    final r = await _hub.snapshot(id);
    if (isClosed) return;
    final bytes = r.valueOrNull;
    if (bytes == null) return;
    emit(
      state.copyWith(
        snapshots: {...state.snapshots, id: bytes},
        snapshotAt: {...state.snapshotAt, id: _clock.now()},
      ),
    );
  }

  void _onUpdate(HubUpdate u) {
    if (isClosed) return;
    switch (u) {
      case CameraUpdated(:final camera):
        final before = state.cameras.where((c) => c.id == camera.id);
        final known = before.isNotEmpty;
        // Back online (the network came back): a new picture at once, not
        // at the next 10 s refresh.
        final back = known && !before.first.isOnline && camera.isOnline;
        emit(
          state.copyWith(
            cameras: known
                ? [
                    for (final c in state.cameras)
                      if (c.id == camera.id) camera else c,
                  ]
                : [...state.cameras, camera],
            // A picture from before privacy mode is never shown again.
            snapshots: camera.isPrivate
                ? ({...state.snapshots}..remove(camera.id))
                : null,
            snapshotAt: camera.isPrivate
                ? ({...state.snapshotAt}..remove(camera.id))
                : null,
          ),
        );
        if (camera.isOnline &&
            (back || !state.snapshots.containsKey(camera.id)) &&
            _hub.permissionsOn(camera.id).live) {
          unawaited(_snapshot(camera.id));
        }
      case EventArrived(:final event):
        emit(
          state.copyWith(
            cameras: [
              for (final c in state.cameras)
                if (c.id == event.cameraId)
                  c.copyWith(lastEventAt: event.startedAt)
                else
                  c,
            ],
          ),
        );
      case CameraRemoved(:final cameraId):
        emit(
          state.copyWith(
            cameras: [
              for (final c in state.cameras)
                if (c.id != cameraId) c,
            ],
            snapshots: {...state.snapshots}..remove(cameraId),
            snapshotAt: {...state.snapshotAt}..remove(cameraId),
          ),
        );
      case ModeChanged(:final mode):
        emit(state.copyWith(mode: mode));
      case AlertsChanged(:final alerts):
        emit(state.copyWith(alerts: alerts));
      // What this phone kept changed on the hub (ADR 0120).
      case Resynced() || ReadsRefreshed():
        unawaited(refresh());
      case LinkChanged(:final link):
        emit(state.copyWith(link: link));
      case GroupsChanged(:final groups):
        emit(state.copyWith(groups: groups));
      case ClipChanged() ||
          StaleChanged() ||
          ClipRemoved() ||
          AccessChanged() ||
          RingArrived() ||
          RecordingStopped() ||
          PairRequestArrived() ||
          PairRequestClosed():
        break;
    }
  }

  /// Home ↔ Away. Optimistic: the switch moves at once and moves back if
  /// the hub refuses.
  // --- Organising (owners and admins): rename, group, remove. Each refreshes
  // the list once it's done; the failure, if any, is the screen's to show.

  CameraOrganizer get _organizer => CameraOrganizer(_hub);

  /// The hub's renamed camera shows at once, then the list refreshes.
  Future<AppFailure?> renameCamera(String id, String name) async {
    final r = await _organizer.rename(id, name);
    if (r case Ok(:final value) when !isClosed) {
      emit(
        state.copyWith(
          cameras: [
            for (final c in state.cameras)
              if (c.id == id) value else c,
          ],
        ),
      );
    }
    if (!isClosed) await refresh();
    return r.failureOrNull;
  }

  Future<AppFailure?> setCameraGroups(String id, Set<String> groupIds) =>
      _thenRefresh(_organizer.setGroups(id, groupIds, state.groups));

  /// A group made from a camera's sheet, with that camera in it.
  Future<Result<Group>> createGroup(String name, {String? withCamera}) async {
    final r = await _organizer.createGroup(name, cameraIds: [?withCamera]);
    if (r.isOk) unawaited(refresh());
    return r;
  }

  Future<AppFailure?> removeCamera(String id) =>
      _thenRefresh(_organizer.remove(id));

  Future<AppFailure?> _thenRefresh<T>(Future<Result<T>> call) async {
    final r = await call;
    if (!isClosed) await refresh();
    return r.failureOrNull;
  }

  Future<void> setMode(HubMode mode) async {
    final before = state.mode;
    if (before?.mode == mode) return;
    emit(
      state.copyWith(
        mode: ModeState(
          mode: mode,
          since: _clock.now(),
          changedBy: before?.changedBy,
        ),
      ),
    );
    final r = await _hub.setMode(mode);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(mode: value));
      case Err(:final failure):
        final reverted = CamerasState(
          status: state.status,
          hub: state.hub,
          cameras: state.cameras,
          groups: state.groups,
          accessFrom: state.accessFrom,
          snapshots: state.snapshots,
          snapshotAt: state.snapshotAt,
          mode: before,
          link: state.link,
          failure: failure,
          fromCache: state.fromCache,
          network: state.network,
          phoneOnly: state.phoneOnly,
          effectId: state.effectId,
        );
        emit(reverted.withEffect(CamerasEffect.modeFailed));
    }
  }

  @override
  Future<void> close() {
    _network?.removeListener(_networkChanged);
    _timer?.cancel();
    unawaited(_sub?.cancel());
    return super.close();
  }
}
