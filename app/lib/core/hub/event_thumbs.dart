import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/hub/hub_repository.dart';

/// Event snapshots, fetched once and kept in a small LRU (events list,
/// event detail, the camera view's recent strip).
class EventThumbs {
  EventThumbs({this.capacity = 80});

  final int capacity;
  final _cache = <String, Uint8List>{};
  final _pending = <String, Future<Uint8List?>>{};
  final _previews = <String, _Preview>{};

  Uint8List? peek(String hubId, String eventId) => _cache['$hubId/$eventId'];

  Future<Uint8List?> load(HubRepository hub, String eventId) async {
    final key = '${hub.hubId}/$eventId';
    final hit = _cache.remove(key);
    if (hit != null) {
      _cache[key] = hit;
      return hit;
    }
    final pending = _pending[key];
    if (pending != null) return await pending;
    final fetch = _fetch(hub, eventId, key);
    _pending[key] = fetch;
    return await fetch;
  }

  Future<Uint8List?> _fetch(
    HubRepository hub,
    String eventId,
    String key,
  ) async {
    final r = await hub.eventSnapshot(eventId);
    unawaited(_pending.remove(key));
    final bytes = r.valueOrNull;
    if (bytes != null) {
      _cache[key] = bytes;
      while (_cache.length > capacity) {
        _cache.remove(_cache.keys.first);
      }
    }
    return bytes;
  }

  /// The picture an alert carried ([picture], fetched from the hub's helper
  /// with the alert's own key), for the event page the tap opens: it shows
  /// before the hub is reached and never stands in for the hub's own
  /// snapshot, which replaces it when it comes. Kept in memory only, for a
  /// few events (ADR 0023).
  void preview(String hubId, String eventId, Future<Uint8List?> picture) {
    final key = '$hubId/$eventId';
    final old = _previews.remove(key);
    final p = old?.bytes != null ? old! : _Preview(picture);
    _previews[key] = p;
    while (_previews.length > 4) {
      _previews.remove(_previews.keys.first);
    }
    unawaited(
      picture.then<void>((bytes) {
        // A second tap whose fetch failed keeps what the first one had.
        if (bytes != null) p.bytes = bytes;
      }, onError: (_) {}),
    );
  }

  /// The alert's picture, once it has come.
  Uint8List? peekPreview(String hubId, String eventId) =>
      _previews['$hubId/$eventId']?.bytes;

  /// The alert's picture on its way (null when the alert had none, or it
  /// isn't kept any more); completes with null when it didn't come.
  Future<Uint8List?>? previewOf(String hubId, String eventId) =>
      _previews['$hubId/$eventId']?.future;

  /// Drops every picture kept for [hubId] (its snapshots and its alerts'
  /// pictures): the hub is forgotten on this phone.
  void clearHub(String hubId) {
    final prefix = '$hubId/';
    _cache.removeWhere((k, _) => k.startsWith(prefix));
    _previews.removeWhere((k, _) => k.startsWith(prefix));
  }

  void clear() {
    _cache.clear();
    _previews.clear();
  }
}

class _Preview {
  _Preview(this.future);
  final Future<Uint8List?> future;
  Uint8List? bytes;
}
