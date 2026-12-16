import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/widgets.dart';

String roleLabel(AppLocalizations l, HubRole r) => switch (r) {
  HubRole.owner => l.sharingRoleOwner,
  HubRole.admin => l.sharingRoleAdmin,
  HubRole.member => l.sharingRoleMember,
  HubRole.viewer => l.sharingRoleViewer,
  HubRole.guest => l.sharingRoleGuest,
};

String roleHelper(AppLocalizations l, HubRole r) => switch (r) {
  HubRole.owner => l.sharingRoleOwnerHelper,
  HubRole.admin => l.sharingRoleAdminHelper,
  HubRole.member => l.sharingRoleMemberHelper,
  HubRole.viewer => l.sharingRoleViewerHelper,
  HubRole.guest => l.sharingRoleGuestHelper,
};

IconData roleIcon(HubRole r) => switch (r) {
  HubRole.owner => CsIconsFill.crown,
  HubRole.admin => CsIconsFill.userGear,
  HubRole.member => CsIconsFill.user,
  HubRole.viewer => CsIconsFill.eye,
  HubRole.guest => CsIconsFill.clockUser,
};

/// "Live only", "History only"; null when both (ADR 0042).
String? permissionsLabel(AppLocalizations l, DevicePermissions p) => p.isFull
    ? null
    : (p.live ? l.shareDeviceLiveOnly : l.shareDeviceHistoryOnly);

/// What a person may see: "By camera" when some camera has its own (ADR
/// 0046), else [permissionsLabel].
String? accessLabel(AppLocalizations l, Device d) =>
    d.cameraPermissions.isNotEmpty && !d.role.manages
    ? l.perCameraLabel
    : permissionsLabel(l, d.permissions);

/// The cameras a device watches now, by name ("Front Door, Backyard"), or
/// null when none.
String? watchingLabel(Device d, List<Camera> cameras) {
  if (d.watching.isEmpty) return null;
  return [
    for (final id in d.watching)
      cameras.where((c) => c.id == id).firstOrNull?.name ?? id,
  ].join(', ');
}

/// "All cameras", "Outside, Garage", "Outside + 2 cameras", "3 cameras".
String scopeLabel(AppLocalizations l, Scope scope, List<Group> groups) {
  if (scope.all) return l.sharingAllCameras;
  final names = [
    for (final g in groups)
      if (scope.groups.contains(g.id)) g.name,
  ];
  final cameras = scope.cameras.length;
  if (names.isEmpty) return l.sharingScopeCount(cameras);
  final joined = names.join(', ');
  return cameras == 0 ? joined : '$joined + ${l.sharingScopeCount(cameras)}';
}
