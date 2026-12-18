/// What an open camera page does with a ring tapped for its camera: [talk]
/// when the alert's own Answer was tapped, else the ring's Talk and Dismiss.
typedef RingTap = void Function({required bool talk});

/// The camera pages open now, so a ring tapped for a camera whose page is
/// already on top reaches that page instead of opening nothing (ADR 0023,
/// 2026-12-17). The page on top for a camera is the one opened last.
class RingPages {
  final _open = <String, List<RingTap>>{};

  /// A camera page that takes ring taps for [cameraId] until the returned
  /// function is called (when it closes).
  void Function() add(String cameraId, RingTap onTap) {
    (_open[cameraId] ??= []).add(onTap);
    return () {
      final taps = _open[cameraId];
      if (taps == null) return;
      taps.remove(onTap);
      if (taps.isEmpty) _open.remove(cameraId);
    };
  }

  /// Hands a ring tap to [cameraId]'s newest open page. False when none is
  /// open.
  bool tap(String cameraId, {required bool talk}) {
    final taps = _open[cameraId];
    if (taps == null || taps.isEmpty) return false;
    taps.last(talk: talk);
    return true;
  }
}
