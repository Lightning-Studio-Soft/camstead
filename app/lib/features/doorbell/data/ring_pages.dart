import 'package:camstead/core/push/alert_routes.dart' show RingSpot;

/// What an open camera page does with a ring tapped for its camera: [talk]
/// when the alert's own Answer was tapped, else the ring's Talk and Dismiss.
typedef RingTap = void Function({required bool talk});

/// The camera pages open now, so a ring tapped for a camera whose page is
/// already showing reaches that page instead of opening nothing (ADR 0023,
/// 2026-12-17). Which one shows is the router's to say ([RingSpot]: the
/// page `/camera/<id>` on top, or the list on top with the camera in its
/// pane), so a pane under a page, or a page under another, takes none.
class RingPages {
  final _open = <String, List<({RingTap tap, RingSpot spot})>>{};

  /// A camera page at [spot] that takes ring taps for [cameraId] until the
  /// returned function is called (when it closes).
  void Function() add(
    String cameraId,
    RingTap onTap, {
    RingSpot spot = RingSpot.page,
  }) {
    final page = (tap: onTap, spot: spot);
    (_open[cameraId] ??= []).add(page);
    return () {
      final pages = _open[cameraId];
      if (pages == null) return;
      pages.remove(page);
      if (pages.isEmpty) _open.remove(cameraId);
    };
  }

  /// Hands a ring tap to the newest page of [cameraId] at [spot]. False
  /// when none is open there: the ring opens a page as usual.
  bool tap(
    String cameraId, {
    required bool talk,
    RingSpot spot = RingSpot.page,
  }) {
    final pages = _open[cameraId];
    if (pages == null) return false;
    for (final page in pages.reversed) {
      if (page.spot != spot) continue;
      page.tap(talk: talk);
      return true;
    }
    return false;
  }
}
