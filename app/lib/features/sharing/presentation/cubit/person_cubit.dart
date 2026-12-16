import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:clock/clock.dart';
import 'package:collection/collection.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum PersonEffect { saved, removed, handedOver, failed }

class PersonState extends Equatable {
  const PersonState({
    this.loading = true,
    this.device,
    this.draft,
    this.cameras = const [],
    this.groups = const [],
    this.saving = false,
    this.failure,
    this.effect,
    this.effectId = 0,
    this.timeZone = 'UTC',
  });

  final bool loading;

  /// The person as the hub last answered.
  final Device? device;

  /// Their access being edited.
  final AccessDraft? draft;
  final List<Camera> cameras;
  final List<Group> groups;
  final bool saving;
  final AppFailure? failure;
  final PersonEffect? effect;
  final int effectId;

  /// The phone's IANA zone, for new guest hours.
  final String timeZone;

  PersonState copyWith({
    bool? loading,
    Device? device,
    AccessDraft? draft,
    List<Camera>? cameras,
    List<Group>? groups,
    bool? saving,
    AppFailure? failure,
    PersonEffect? effect,
    String? timeZone,
  }) => PersonState(
    loading: loading ?? this.loading,
    device: device ?? this.device,
    draft: draft ?? this.draft,
    cameras: cameras ?? this.cameras,
    groups: groups ?? this.groups,
    saving: saving ?? this.saving,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    timeZone: timeZone ?? this.timeZone,
  );

  @override
  List<Object?> get props => [
    loading,
    device,
    draft,
    cameras,
    groups,
    saving,
    failure,
    effect,
    effectId,
  ];
}

AccessDraft draftOf(Device d) => AccessDraft(
  role: d.role,
  scope: d.scope,
  guest: d.guest,
  permissions: d.permissions,
  cameraPermissions: d.cameraPermissions,
);

/// One paired phone: its role, which cameras it sees, live view and
/// history (camera by camera), guest access; remove it (at once: its live
/// video stops), or hand it the hub (ADR 0009, 0042, 0046).
class PersonCubit extends Cubit<PersonState> {
  PersonCubit(
    HubRepository hub,
    this.deviceId, {
    required Clock clock,
    Future<String> Function()? timeZone,
  }) : _hub = hub,
       _clock = clock,
       _timeZone = timeZone ?? _utc,
       super(const PersonState());

  final HubRepository _hub;
  final String deviceId;
  final Clock _clock;
  final Future<String> Function() _timeZone;

  static Future<String> _utc() async => 'UTC';

  DateTime get now => _clock.now();

  /// The roles this phone may give.
  List<HubRole> get roles => _hub.role.grantable;

  bool get canEdit {
    final d = state.device;
    return d != null && !d.current && _hub.role.canEdit(d.role);
  }

  /// Only the owner hands the hub over, to someone else.
  bool get canHandOver {
    final d = state.device;
    return d != null &&
        !d.current &&
        _hub.role == HubRole.owner &&
        d.role != HubRole.owner;
  }

  bool get dirty {
    final d = state.device;
    final draft = state.draft;
    return d != null && draft != null && draft != draftOf(d);
  }

  bool get canSave =>
      canEdit && dirty && !state.saving && state.draft!.problem(now) == null;

  Future<void> load() async {
    final devicesF = _hub.devices();
    final camerasF = _hub.cameras();
    final groupsF = _hub.groups();
    final devices = await devicesF;
    final cameras = await camerasF;
    final groups = await groupsF;
    final zone = await _timeZone();
    if (isClosed) return;
    final device = devices.valueOrNull
        ?.where((d) => d.id == deviceId)
        .firstOrNull;
    emit(
      state.copyWith(
        loading: false,
        timeZone: zone,
        device: device,
        draft: device == null ? null : draftOf(device),
        cameras: cameras.valueOrNull,
        groups: groups.valueOrNull,
        failure: devices.failureOrNull,
      ),
    );
  }

  void edit(AccessDraft draft) => emit(state.copyWith(draft: draft));

  Future<void> save() async {
    if (!canSave) return;
    final d = state.device!;
    final draft = state.draft!;
    final manages = draft.role.manages;
    final permissionsChanged = draft.permissions != d.permissions;
    final cameras = draft.cameraPermissionsIn(state.groups);
    final camerasChanged = !const MapEquality<String, DevicePermissions>()
        .equals(cameras, d.cameraPermissions);
    emit(state.copyWith(saving: true));
    final r = await _hub.updateDevice(
      d.id,
      DeviceAccessPatch(
        role: draft.role == d.role ? null : draft.role,
        scope: manages ? null : draft.scope,
        guest: draft.role == HubRole.guest ? draft.guest : null,
        // Only a change: absent ones stay as they are.
        permissions: manages || !permissionsChanged ? null : draft.permissions,
        // `permissions` alone is for every camera (ADR 0046): each
        // camera's own go with it unless they're sent.
        cameraPermissions:
            !manages &&
                (camerasChanged || (permissionsChanged && cameras.isNotEmpty))
            ? cameras
            : null,
      ),
    );
    _settle(r, PersonEffect.saved);
  }

  Future<void> handOver() async {
    if (!canHandOver) return;
    emit(state.copyWith(saving: true));
    final r = await _hub.updateDevice(
      deviceId,
      const DeviceAccessPatch(role: HubRole.owner),
    );
    _settle(r, PersonEffect.handedOver);
  }

  void _settle(Result<Device> r, PersonEffect done) {
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            saving: false,
            device: value,
            draft: draftOf(value),
            effect: done,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            failure: failure,
            effect: PersonEffect.failed,
          ),
        );
    }
  }

  Future<void> remove() async {
    if (!canEdit || state.saving) return;
    emit(state.copyWith(saving: true));
    final r = await _hub.removeDevice(deviceId);
    if (isClosed) return;
    switch (r) {
      case Ok():
        emit(state.copyWith(saving: false, effect: PersonEffect.removed));
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            failure: failure,
            effect: PersonEffect.failed,
          ),
        );
    }
  }
}
