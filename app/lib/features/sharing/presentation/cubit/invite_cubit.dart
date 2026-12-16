import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum InviteEffect { failed }

/// How long an invite link works: an hour, a day or a week.
const inviteLasts = [60, 1440, 10080];

class InviteState extends Equatable {
  const InviteState({
    required this.draft,
    this.loading = true,
    this.cameras = const [],
    this.groups = const [],
    this.lastsMinutes = 1440,
    this.creating = false,
    this.invite,
    this.failure,
    this.effect,
    this.effectId = 0,
    this.timeZone = 'UTC',
  });

  final AccessDraft draft;
  final bool loading;
  final List<Camera> cameras;
  final List<Group> groups;
  final int lastsMinutes;
  final bool creating;

  /// The link to show as a QR code, once made.
  final PairingCode? invite;
  final AppFailure? failure;
  final InviteEffect? effect;
  final int effectId;

  /// The phone's IANA zone, for new guest hours.
  final String timeZone;

  InviteState copyWith({
    AccessDraft? draft,
    bool? loading,
    List<Camera>? cameras,
    List<Group>? groups,
    int? lastsMinutes,
    bool? creating,
    PairingCode? invite,
    bool clearInvite = false,
    AppFailure? failure,
    InviteEffect? effect,
    String? timeZone,
  }) => InviteState(
    draft: draft ?? this.draft,
    loading: loading ?? this.loading,
    cameras: cameras ?? this.cameras,
    groups: groups ?? this.groups,
    lastsMinutes: lastsMinutes ?? this.lastsMinutes,
    creating: creating ?? this.creating,
    invite: clearInvite ? null : invite ?? this.invite,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    timeZone: timeZone ?? this.timeZone,
  );

  @override
  List<Object?> get props => [
    draft,
    loading,
    cameras,
    groups,
    lastsMinutes,
    creating,
    invite,
    failure,
    effect,
    effectId,
  ];
}

/// Invite someone: a role, which cameras, live view and history, guest
/// access (a day by default, ending by itself), how long the link works;
/// then a one-time link to show as a QR code (ADR 0009, 0042).
///
/// From a camera's page ([cameraId], its Share row) the invite starts at
/// that camera alone, for a viewer; the person inviting can still widen it.
class InviteCubit extends Cubit<InviteState> {
  InviteCubit(
    HubRepository hub, {
    required Clock clock,
    Future<String> Function()? timeZone,
    this.cameraId,
    this.agreeFirst = agreeToTermsFirst,
  }) : _hub = hub,
       _clock = clock,
       _timeZone = timeZone ?? _utc,
       super(InviteState(draft: _startDraft(hub.role, cameraId)));

  /// The camera whose page this was opened from, or null for every camera.
  final String? cameraId;

  /// Sharing waits for the terms when they changed (an account action).
  final Future<bool> Function() agreeFirst;

  /// Every camera for a member; one camera for a viewer, who watches it
  /// and looks back but can't steer it, sound its siren or set Home/Away
  /// for the whole home. A guest's access would end in a day, which
  /// sharing a camera doesn't suggest.
  static AccessDraft _startDraft(HubRole by, String? cameraId) {
    final grantable = by.grantable;
    HubRole pick(HubRole wanted) =>
        grantable.contains(wanted) ? wanted : grantable.firstOrNull ?? wanted;
    if (cameraId == null) return AccessDraft(role: pick(HubRole.member));
    return AccessDraft(
      role: pick(HubRole.viewer),
      scope: Scope(all: false, cameras: [cameraId]),
    );
  }

  final HubRepository _hub;
  final Clock _clock;
  final Future<String> Function() _timeZone;

  static Future<String> _utc() async => 'UTC';

  /// The roles this phone may give.
  List<HubRole> get roles => _hub.role.grantable;

  DateTime get now => _clock.now();

  bool get canCreate =>
      !state.loading &&
      !state.creating &&
      roles.contains(state.draft.role) &&
      state.draft.problem(now) == null;

  Future<void> load() async {
    final camerasF = _hub.cameras();
    final groupsF = _hub.groups();
    final cameras = await camerasF;
    final groups = await groupsF;
    final zone = await _timeZone();
    if (isClosed) return;
    final list = cameras.valueOrNull;
    final id = cameraId;
    // The camera was removed meanwhile: nothing picked, rather than an id
    // the hub would refuse.
    final gone =
        id != null &&
        list != null &&
        !list.any((c) => c.id == id) &&
        state.draft.scope.cameras.contains(id);
    emit(
      state.copyWith(
        draft: gone ? state.draft.toggleCamera(id) : null,
        loading: false,
        timeZone: zone,
        cameras: cameras.valueOrNull,
        groups: groups.valueOrNull,
        failure: cameras.failureOrNull,
      ),
    );
  }

  void edit(AccessDraft draft) => emit(state.copyWith(draft: draft));

  void setLasts(int minutes) => emit(state.copyWith(lastsMinutes: minutes));

  Future<void> create() async {
    if (!canCreate) return;
    if (!await agreeFirst() || isClosed || !canCreate) return;
    emit(state.copyWith(creating: true));
    final d = state.draft;
    final r = await _hub.createInvite(
      InviteRequest(
        role: d.role,
        scope: d.effectiveScope,
        guest: d.role == HubRole.guest ? d.guest : null,
        expiresInMinutes: state.lastsMinutes,
        permissions: d.effectivePermissions,
        // Each camera's own (ADR 0046), for the cameras picked.
        cameraPermissions: d.cameraPermissionsIn(state.groups),
      ),
    );
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(creating: false, invite: value));
      case Err(:final failure):
        emit(
          state.copyWith(
            creating: false,
            failure: failure,
            effect: InviteEffect.failed,
          ),
        );
    }
  }

  /// Back to the choices, for another invite.
  void again() => emit(state.copyWith(clearInvite: true));
}
