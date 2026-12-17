import 'dart:typed_data';

/// A ring's picture from its alert, held for the camera screen the alert
/// opens (ADR 0023, 2026-12-17): it comes from the helper with the alert's
/// own key, so it shows at once, before the hub is reached. Taken once;
/// nothing is written anywhere.
class RingPictures {
  final _byCamera = <String, Future<Uint8List?>>{};

  void put(String cameraId, Future<Uint8List?> picture) =>
      _byCamera[cameraId] = picture;

  /// The picture fetched for [cameraId]'s ring, once; null when none was.
  Future<Uint8List?>? take(String cameraId) => _byCamera.remove(cameraId);
}
