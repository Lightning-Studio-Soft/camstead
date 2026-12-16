import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';

/// A circle around home for one hub, and what a background geofence callback
/// needs to reach that hub without the app's database: its addresses,
/// pinned certificate and key (none of it secret; the token stays in the
/// secret store).
class HomeFence {
  const HomeFence({
    required this.hub,
    required this.latitude,
    required this.longitude,
    this.radiusMeters = defaultRadius,
  });

  /// Big enough for GPS noise and the street outside; Wi-Fi presence covers
  /// the moments inside it.
  static const defaultRadius = 150.0;

  final PairedHub hub;
  final double latitude;
  final double longitude;
  final double radiusMeters;

  static String _key(String hubId) => 'presence.fence.$hubId';

  static HomeFence? read(LocalPrefs prefs, String hubId) {
    final raw = prefs.getString(_key(hubId));
    if (raw == null) return null;
    try {
      return HomeFence.fromJson(asJson(jsonDecode(raw)));
    } on Object {
      return null;
    }
  }

  Future<void> save(LocalPrefs prefs) =>
      prefs.setString(_key(hub.id), jsonEncode(toJson()));

  /// Keeps the background copy of the hub's addresses and helper current.
  static Future<void> refreshHub(LocalPrefs prefs, PairedHub hub) async {
    final fence = read(prefs, hub.id);
    if (fence == null) return;
    await HomeFence(
      hub: hub,
      latitude: fence.latitude,
      longitude: fence.longitude,
      radiusMeters: fence.radiusMeters,
    ).save(prefs);
  }

  static Future<void> clear(LocalPrefs prefs, String hubId) =>
      prefs.remove(_key(hubId));

  factory HomeFence.fromJson(Json j) {
    final h = asJson(j['hub']);
    final last = h['lastAddress'] as String?;
    return HomeFence(
      hub: PairedHub(
        id: h['id'] as String,
        name: h['name'] as String,
        addresses: [
          for (final a in asStrings(h['addresses'])) ?HubAddress.tryParse(a),
        ],
        vpnAddresses: [
          for (final a in asStrings(h['vpnAddresses'])) ?HubAddress.tryParse(a),
        ],
        helperUrl: h['helperUrl'] as String?,
        fingerprint: h['fingerprint'] as String,
        publicKey: h['publicKey'] as String,
        deviceId: h['deviceId'] as String,
        role: HubRole.fromWire(h['role']),
        pairedAt: parseTime(h['pairedAt']),
        lastAddress: last == null ? null : HubAddress.tryParse(last),
      ),
      latitude: (j['latitude'] as num).toDouble(),
      longitude: (j['longitude'] as num).toDouble(),
      radiusMeters: (j['radiusMeters'] as num?)?.toDouble() ?? defaultRadius,
    );
  }

  Json toJson() => {
    'hub': {
      'id': hub.id,
      'name': hub.name,
      'addresses': hub.addresses.map((a) => a.toString()).toList(),
      'vpnAddresses': hub.vpnAddresses.map((a) => a.toString()).toList(),
      'helperUrl': hub.helperUrl,
      'fingerprint': hub.fingerprint,
      'publicKey': hub.publicKey,
      'deviceId': hub.deviceId,
      'role': hub.role.name,
      'pairedAt': formatTime(hub.pairedAt),
      'lastAddress': hub.lastAddress?.toString(),
    },
    'latitude': latitude,
    'longitude': longitude,
    'radiusMeters': radiusMeters,
  };
}
