import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:equatable/equatable.dart';

/// How long a guest's access lasts, as picked (ADR 0042): a day or a week
/// from now, or until a chosen date. The hub only knows the end
/// (`guest.until`), and removes the guest by itself when it passes.
enum GuestLasts {
  day(Duration(hours: 24)),
  week(Duration(days: 7)),

  /// A date from the picker (to its last minute).
  date(null);

  GuestLasts(this.span);

  /// From now; null for a picked date.
  final Duration? span;
}

/// A role, a scope, what the person may see (live view, history; camera by
/// camera) and, for guests, guest access being edited, for an invite or a
/// person (ADR 0009, 0042, 0046).
class AccessDraft extends Equatable {
  const AccessDraft({
    required this.role,
    this.scope = Scope.everything,
    this.guest,
    this.permissions = DevicePermissions.full,
    this.cameraPermissions = const {},
    this.lasts = GuestLasts.date,
  });

  /// Where an answer to someone asking to join starts: the least one of
  /// [roles] gives.
  factory AccessDraft.least(List<HubRole> roles) => AccessDraft(
    role: roles.contains(HubRole.viewer)
        ? HubRole.viewer
        : roles.firstOrNull ?? HubRole.viewer,
  );

  /// A new guest's defaults: a day from now, any time.
  static GuestAccess freshGuest(DateTime now) =>
      GuestAccess(until: now.add(GuestLasts.day.span!).toUtc());

  /// Weekday working hours in [timeZone], for "Set hours".
  static GuestHours freshHours(String timeZone) => GuestHours(
    days: const [
      Weekday.mon,
      Weekday.tue,
      Weekday.wed,
      Weekday.thu,
      Weekday.fri,
    ],
    start: '09:00',
    end: '17:00',
    timeZone: timeZone,
  );

  final HubRole role;
  final Scope scope;
  final GuestAccess? guest;

  /// Live view and history (ADR 0042); ignored for owners and admins. The
  /// default for cameras without their own.
  final DevicePermissions permissions;

  /// The cameras whose live view or history differ from [permissions]
  /// (ADR 0046). Entries for cameras the scope leaves out are kept while
  /// editing (picking the camera again brings them back) and left out of
  /// what is sent ([cameraPermissionsIn]).
  final Map<String, DevicePermissions> cameraPermissions;

  /// How the guest's end was picked (the end itself is [guest]'s `until`).
  final GuestLasts lasts;

  /// Owners and admins always see every camera.
  bool get pickCameras => !role.manages;

  /// Owners and admins always have live view and history.
  bool get pickPermissions => !role.manages;

  /// What an invite, or an approval, with this access asks the hub for.
  InviteRequest invite({required List<Group> groups, int? expiresInMinutes}) =>
      InviteRequest(
        role: role,
        scope: effectiveScope,
        guest: role == HubRole.guest ? guest : null,
        expiresInMinutes: expiresInMinutes,
        permissions: effectivePermissions,
        // Each camera's own (ADR 0046), for the cameras picked.
        cameraPermissions: cameraPermissionsIn(groups),
      );

  /// The scope the hub will apply.
  Scope get effectiveScope => role.manages ? Scope.everything : scope;

  /// What the hub will apply.
  DevicePermissions get effectivePermissions =>
      role.manages ? DevicePermissions.full : permissions;

  /// What the person may do with [cameraId] (ADR 0046).
  DevicePermissions permissionsOn(String cameraId) => role.manages
      ? DevicePermissions.full
      : cameraPermissions[cameraId] ?? permissions;

  /// The entries to send: none for owners and admins; only cameras in the
  /// scope (groups resolved) whose own differ from [permissions].
  Map<String, DevicePermissions> cameraPermissionsIn(List<Group> groups) =>
      role.manages
      ? const {}
      : {
          for (final e in cameraPermissions.entries)
            if (e.value != permissions && scope.sees(e.key, groups))
              e.key: e.value,
        };

  /// Why it can't be saved yet, or null.
  AccessProblem? problem(DateTime now) {
    if (pickCameras && scope.isEmpty) return AccessProblem.noCameras;
    if (pickPermissions && permissions.isNone) {
      return AccessProblem.noPermissions;
    }
    if (role == HubRole.guest) {
      final g = guest;
      if (g == null || !g.until.isAfter(now)) return AccessProblem.guestEnded;
      final h = g.hours;
      if (h != null && (h.days.isEmpty || h.start == h.end)) {
        return AccessProblem.guestHours;
      }
    }
    return null;
  }

  AccessDraft _copy({
    HubRole? role,
    Scope? scope,
    GuestAccess? guest,
    bool clearGuest = false,
    DevicePermissions? permissions,
    Map<String, DevicePermissions>? cameraPermissions,
    GuestLasts? lasts,
  }) => AccessDraft(
    role: role ?? this.role,
    scope: scope ?? this.scope,
    guest: clearGuest ? null : guest ?? this.guest,
    permissions: permissions ?? this.permissions,
    cameraPermissions: cameraPermissions ?? this.cameraPermissions,
    lasts: lasts ?? this.lasts,
  );

  AccessDraft withRole(HubRole next, DateTime now) {
    final becomesGuest = next == HubRole.guest && guest == null;
    return _copy(
      role: next,
      guest: next == HubRole.guest ? guest ?? freshGuest(now) : null,
      clearGuest: next != HubRole.guest,
      lasts: becomesGuest ? GuestLasts.day : null,
    );
  }

  AccessDraft withScope(Scope next) => _copy(scope: next);

  AccessDraft withGuest(GuestAccess next) => _copy(guest: next);

  /// Live view or history on or off for every camera without its own (and
  /// cameras added later); never both off. A camera's own stays unless it
  /// now says the same, so turning one off never turns another on.
  AccessDraft withPermissions(DevicePermissions next) => next.isNone
      ? this
      : _copy(
          permissions: next,
          cameraPermissions: {
            for (final e in cameraPermissions.entries)
              if (e.value != next) e.key: e.value,
          },
        );

  /// One camera's live view or history (ADR 0046); never both off. One
  /// that says what [permissions] says is no longer its own.
  AccessDraft withCameraPermissions(String cameraId, DevicePermissions next) {
    if (next.isNone) return this;
    final cameras = {...cameraPermissions}..remove(cameraId);
    if (next != permissions) cameras[cameraId] = next;
    return _copy(cameraPermissions: cameras);
  }

  /// A day or a week from [now]; a picked date keeps the end as it is
  /// until the picker sets it ([withEnd]).
  AccessDraft withLasts(GuestLasts next, DateTime now) {
    final g = guest;
    if (g == null) return this;
    final span = next.span;
    return _copy(
      lasts: next,
      guest: span == null ? g : g.copyWith(until: now.add(span).toUtc()),
    );
  }

  /// A picked end date: its last minute.
  AccessDraft withEnd(DateTime day) {
    final g = guest;
    if (g == null) return this;
    return _copy(
      lasts: GuestLasts.date,
      guest: g.copyWith(
        until: DateTime(day.year, day.month, day.day, 23, 59).toUtc(),
      ),
    );
  }

  /// All cameras, or a pick (starting from nothing).
  AccessDraft withAll({required bool all}) =>
      withScope(all ? Scope.everything : const Scope(all: false));

  AccessDraft toggleGroup(String id) => withScope(
    Scope(
      all: false,
      groups: _toggle(scope.groups, id),
      cameras: scope.cameras,
    ),
  );

  AccessDraft toggleCamera(String id) => withScope(
    Scope(
      all: false,
      groups: scope.groups,
      cameras: _toggle(scope.cameras, id),
    ),
  );

  static List<String> _toggle(List<String> list, String id) =>
      list.contains(id) ? list.where((x) => x != id).toList() : [...list, id];

  @override
  List<Object?> get props => [
    role,
    scope,
    guest,
    permissions,
    cameraPermissions,
    lasts,
  ];
}

enum AccessProblem { noCameras, noPermissions, guestEnded, guestHours }

/// How many cameras [scope] reaches today (groups resolved).
int scopeCameraCount(Scope scope, List<Camera> cameras, List<Group> groups) =>
    scope.all
    ? cameras.length
    : cameras.where((c) => scope.sees(c.id, groups)).length;
