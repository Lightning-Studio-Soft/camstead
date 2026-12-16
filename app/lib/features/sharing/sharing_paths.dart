/// People, invites and camera groups (root navigator, over the tab bar).
abstract final class SharingPaths {
  static const invite = '/settings/hub/invite';

  /// The invite started at one camera (its page's Share row).
  static String inviteCamera(String id) =>
      '$invite?$cameraQuery=${Uri.encodeQueryComponent(id)}';

  /// The query that names [inviteCamera]'s camera.
  static const cameraQuery = 'camera';

  static const people = '/settings/hub/people';

  /// Phones asking to join (ADR 0107).
  static const requests = '/settings/hub/requests';
  static const groups = '/settings/cameras/groups';
  static const newGroup = '/settings/cameras/groups/new';
  static String person(String id) => '$people/${Uri.encodeComponent(id)}';
  static String group(String id) => '$groups/${Uri.encodeComponent(id)}';
}
