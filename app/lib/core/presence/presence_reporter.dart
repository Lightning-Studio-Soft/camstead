import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/presence/geofencer.dart';
import 'package:camstead/core/presence/home_fence.dart';
import 'package:camstead/core/storage/local_prefs.dart';

/// Presence for automatic Home/Away.
///
/// Wi-Fi presence: while this phone shares its presence with a hub, reaching
/// that hub on the home network reports Home and reaching it through the
/// rendezvous reports Away. The open hub is followed, and a report goes out
/// each time its link comes online.
///
/// Location (opt-in, set at home): a geofence around the spot where the
/// phone reached the hub on the LAN reports leaving and coming back even
/// while the app is closed (`onHomeFence`).
class PresenceReporter {
  PresenceReporter({
    required this.sessions,
    required this.prefs,
    this.geofencer,
  });

  final HubSessions sessions;
  final LocalPrefs prefs;

  /// Null where geofencing isn't available (tests, desktop).
  final Geofencer? geofencer;
  HubRepository? _hub;
  StreamSubscription<HubUpdate>? _sub;

  static const notHome = 'not_home';
  static const locationDenied = 'location_denied';
  static const noLocation = 'no_location';
  static const locationOff = 'location_off';

  static String shareKey(String hubId) => 'presence.share.$hubId';
  static String _locationKey(String hubId) => 'presence.location.$hubId';

  /// Whether this phone shares its presence with [hubId].
  bool sharing(String hubId) => prefs.getBool(shareKey(hubId)) ?? false;

  /// Whether a geofence around home reports for [hubId].
  bool usesLocation(String hubId) =>
      prefs.getBool(_locationKey(hubId)) ?? false;

  void start() {
    sessions.addListener(_follow);
    _follow();
  }

  void _follow() {
    final hub = sessions.active;
    if (identical(hub, _hub)) return;
    unawaited(_sub?.cancel());
    _hub = hub;
    if (hub == null) return;
    _sub = hub.updates.listen((u) {
      if (u case LinkChanged(link: HubLink.online)) unawaited(_report(hub));
    });
    if (hub.link == HubLink.online) unawaited(_report(hub));
  }

  /// Starts sharing (reporting where the phone is now) or stops it. The
  /// choice is kept only when the hub took it; stopping also drops the
  /// geofence.
  Future<Result<void>> setSharing(
    HubRepository hub, {
    required bool value,
  }) async {
    final r = await hub.setPresence(home: value ? !hub.isRemote : null);
    if (r is Ok) {
      await prefs.setBool(shareKey(hub.hubId), value: value);
      if (!value && usesLocation(hub.hubId)) {
        await setLocation(hub, value: false);
      }
    }
    return r;
  }

  /// Watches home with a geofence (only at home: the phone must reach the
  /// hub on the LAN, so the circle is drawn where the hub is) or stops.
  Future<Result<void>> setLocation(
    HubRepository hub, {
    required bool value,
  }) async {
    final g = geofencer;
    if (!value) {
      await g?.unwatch(hub.hubId);
      await HomeFence.clear(prefs, hub.hubId);
      await prefs.setBool(_locationKey(hub.hubId), value: false);
      return const Ok(null);
    }
    if (hub.isDemo) {
      await prefs.setBool(_locationKey(hub.hubId), value: true);
      return const Ok(null);
    }
    if (g == null) {
      return const Err(AppFailure(FailureKind.unsupported));
    }
    if (hub.isRemote || hub.link != HubLink.online) {
      return const Err(AppFailure(FailureKind.unknown, code: notHome));
    }
    final paired = sessions.hubs.where((h) => h.id == hub.hubId).firstOrNull;
    if (paired == null) return const Err(AppFailure(FailureKind.notFound));
    final access = await g.requestAccess();
    if (access != LocationAccess.always) {
      return const Err(AppFailure(FailureKind.forbidden, code: locationDenied));
    }
    final here = await g.here();
    if (here == null) {
      return const Err(AppFailure(FailureKind.unknown, code: noLocation));
    }
    final fence = HomeFence(
      hub: paired,
      latitude: here.latitude,
      longitude: here.longitude,
    );
    await fence.save(prefs);
    try {
      await g.watch(
        hub.hubId,
        latitude: fence.latitude,
        longitude: fence.longitude,
        radiusMeters: fence.radiusMeters,
      );
    } on GeofencesUnavailable {
      await HomeFence.clear(prefs, hub.hubId);
      return const Err(AppFailure(FailureKind.unknown, code: locationOff));
    } on Object catch (e) {
      Log.w('presence', 'geofence refused', e);
      await HomeFence.clear(prefs, hub.hubId);
      return const Err(AppFailure(FailureKind.forbidden, code: locationDenied));
    }
    await prefs.setBool(_locationKey(hub.hubId), value: true);
    return const Ok(null);
  }

  Future<void> _report(HubRepository hub) async {
    // Viewers' and guests' presence never counts for Home/Away.
    if (!sharing(hub.hubId) || !hub.role.controls) return;
    final r = await hub.setPresence(home: !hub.isRemote);
    if (r case Err(:final failure)) {
      Log.w('presence', 'report failed: ${failure.kind}');
    }
    // Keep the background copy of the hub's addresses current.
    if (!hub.isRemote && usesLocation(hub.hubId)) {
      final fence = HomeFence.read(prefs, hub.hubId);
      final paired = sessions.hubs.where((h) => h.id == hub.hubId).firstOrNull;
      if (fence != null && paired != null && fence.hub != paired) {
        await HomeFence(
          hub: paired,
          latitude: fence.latitude,
          longitude: fence.longitude,
          radiusMeters: fence.radiusMeters,
        ).save(prefs);
      }
    }
  }

  void dispose() {
    sessions.removeListener(_follow);
    unawaited(_sub?.cancel());
  }
}
