import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/presence/presence_sender.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:geolocator/geolocator.dart';
import 'package:native_geofence/native_geofence.dart';
import 'package:permission_handler/permission_handler.dart';

/// Android has no geofences while Google Location Accuracy is off
/// (Play services error 1000, `GEOFENCE_NOT_AVAILABLE`).
class GeofencesUnavailable implements Exception {
  const GeofencesUnavailable();
}

enum LocationAccess {
  /// Location all the time: geofences fire with the app closed.
  always,

  /// Only while the app is open: not enough for geofences.
  whileInUse,
  denied,
}

/// The phone's geofences around home, one per hub (id = hub id).
abstract interface class Geofencer {
  /// Asks for location all the time (while in use first, as the OS needs).
  Future<LocationAccess> requestAccess();

  /// Where the phone is now, or null when there's no fix.
  Future<({double latitude, double longitude})?> here();

  Future<void> watch(
    String id, {
    required double latitude,
    required double longitude,
    required double radiusMeters,
  });

  Future<void> unwatch(String id);
}

/// iOS region monitoring and Android's GeofencingClient (native_geofence).
class NativeGeofencer implements Geofencer {
  bool _ready = false;

  Future<void> _init() async {
    if (_ready) return;
    await NativeGeofenceManager.instance.initialize();
    _ready = true;
  }

  @override
  Future<LocationAccess> requestAccess() async {
    final inUse = await Permission.locationWhenInUse.request();
    if (!inUse.isGranted) return LocationAccess.denied;
    final always = await Permission.locationAlways.request();
    return always.isGranted ? LocationAccess.always : LocationAccess.whileInUse;
  }

  @override
  Future<({double latitude, double longitude})?> here() async {
    try {
      final p = await Geolocator.getCurrentPosition(
        locationSettings: const LocationSettings(
          timeLimit: Duration(seconds: 20),
        ),
      );
      return (latitude: p.latitude, longitude: p.longitude);
    } on Object catch (e) {
      Log.w('presence', 'no fresh location fix', e);
    }
    // At home the last known position is almost always home.
    try {
      final p = await Geolocator.getLastKnownPosition();
      return p == null ? null : (latitude: p.latitude, longitude: p.longitude);
    } on Object catch (e) {
      Log.w('presence', 'no location', e);
      return null;
    }
  }

  @override
  Future<void> watch(
    String id, {
    required double latitude,
    required double longitude,
    required double radiusMeters,
  }) async {
    await _init();
    try {
      await NativeGeofenceManager.instance.createGeofence(
        Geofence(
          id: id,
          location: Location(latitude: latitude, longitude: longitude),
          radiusMeters: radiusMeters,
          triggers: const {GeofenceEvent.enter, GeofenceEvent.exit},
          iosSettings: const IosGeofenceSettings(initialTrigger: false),
          androidSettings: const AndroidGeofenceSettings(
            initialTriggers: {},
            notificationResponsiveness: Duration(minutes: 1),
          ),
        ),
        onHomeFence,
      );
    } on NativeGeofenceException catch (e) {
      if (e.message?.contains('ApiException: 1000') ?? false) {
        throw const GeofencesUnavailable();
      }
      rethrow;
    }
  }

  @override
  Future<void> unwatch(String id) async {
    await _init();
    try {
      await NativeGeofenceManager.instance.removeGeofenceById(id);
    } on NativeGeofenceException catch (e) {
      Log.w('presence', 'remove geofence ${e.code}');
    }
  }
}

/// A geofence around home fired, often with the app closed: tell that hub.
@pragma('vm:entry-point')
Future<void> onHomeFence(GeofenceCallbackParams params) async {
  final home = switch (params.event) {
    GeofenceEvent.enter => true,
    GeofenceEvent.exit => false,
    GeofenceEvent.dwell => null,
  };
  if (home == null) return;
  final sender = PresenceSender(
    prefs: await LocalPrefs.open(),
    secrets: SecureSecretStore(),
    clock: const Clock(),
    rendezvousUrl: Env.fromDefines().rendezvousUrl,
  );
  for (final fence in params.geofences) {
    // Background reports are only for phones still sharing.
    if (!(sender.prefs.getBool(PresenceReporter.shareKey(fence.id)) ?? false)) {
      continue;
    }
    final r = await sender.send(fence.id, home: home);
    Log.i(
      'presence',
      'geofence ${home ? 'enter' : 'exit'}: '
          '${r.isOk ? 'sent' : r.failureOrNull?.kind}',
    );
  }
}
