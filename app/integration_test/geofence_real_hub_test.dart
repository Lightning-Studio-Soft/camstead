import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/presence/geofencer.dart';
import 'package:camstead/core/presence/home_fence.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';
import 'package:integration_test/integration_test.dart';
import 'package:permission_handler/permission_handler.dart';

/// Background geofencing against a real hub; no screenshots. Pairs a QA
/// device, stores what the geofence callback needs as the app does, puts a
/// real geofence where the emulator is, and asks the host
/// (`docs/qa/2026-10-08-home-away/geofence_qa.sh`) to grant location and
/// move the emulator out and back. The hub must see the phone leave and
/// come home: over the LAN, then (with RENDEZVOUS_URL) with the LAN address
/// blackholed so the callback goes through the rendezvous. The callback runs
/// in the plugin's own background engine, not in this test.
const pairUri = String.fromEnvironment('PAIR_URI');
const hubHost = String.fromEnvironment('HUB_HOST', defaultValue: '10.0.2.2');
const rendezvousUrl = String.fromEnvironment('RENDEZVOUS_URL');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('geofence exit and entry reach the hub', (tester) async {
    final link = PairLink.parse(pairUri);
    final address = HubAddress(hubHost, link.addresses.first.port);
    final secrets = SecureSecretStore();
    final identity = DeviceIdentity(secrets: secrets);
    final pairing = HubClient(address: address, pin: link.fingerprint);
    final paired = await pairing.post(
      '/v1/pair',
      PairRequest(
        code: link.code,
        deviceName: 'Geofence QA',
        platform: 'android',
        publicKey: await identity.publicKey(),
      ).toJson(),
      PairResponse.fromJson,
    );
    pairing.close();
    expect(paired.isOk, isTrue, reason: '${paired.failureOrNull}');
    final result = paired.valueOrNull!;
    final hub = PairedHub(
      id: result.hub.id,
      name: result.hub.name,
      addresses: [address],
      fingerprint: link.fingerprint,
      publicKey: result.hub.publicKey,
      deviceId: result.deviceId,
      role: result.role,
      pairedAt: DateTime.utc(2026, 10, 9),
    );
    final direct = HubClient(
      address: address,
      pin: link.fingerprint,
      token: result.token,
    );
    final prefs = await LocalPrefs.open();
    final geo = NativeGeofencer();
    addTearDown(() async {
      await geo.unwatch(hub.id);
      await HomeFence.clear(prefs, hub.id);
      await prefs.remove(PresenceReporter.shareKey(hub.id));
      await secrets.delete(HubStore.tokenKey(hub.id));
      // Only the device created by this journey is removed.
      await direct.send('DELETE', '/v1/devices/${hub.deviceId}');
      direct.close();
    });
    await secrets.write(HubStore.tokenKey(hub.id), result.token);
    await prefs.setBool(PresenceReporter.shareKey(hub.id), value: true);
    // Starting point, like turning sharing on at home.
    expect(
      (await direct.send(
        'PUT',
        '/v1/devices/current/presence',
        body: const PresenceRequest(home: true).toJson(),
      )).isOk,
      isTrue,
    );

    step('grant');
    for (var i = 0; i < 60 && !await Permission.locationAlways.isGranted; i++) {
      await Future<void>.delayed(const Duration(seconds: 1));
    }
    expect(await Permission.locationAlways.isGranted, isTrue);
    // The emulator only evaluates geofences while something reads location.
    final positions = Geolocator.getPositionStream(
      locationSettings: const LocationSettings(distanceFilter: 0),
    ).listen((_) {});
    addTearDown(positions.cancel);

    Future<bool?> presence() async {
      final r = await direct.get(
        '/v1/devices',
        (j) => DeviceList.fromJson(j).devices,
      );
      return r.valueOrNull
          ?.where((d) => d.id == hub.deviceId)
          .firstOrNull
          ?.presence
          ?.home;
    }

    Future<void> expectPresence(String label, {required bool home}) async {
      final started = Stopwatch()..start();
      step(label);
      while (started.elapsed < const Duration(minutes: 4)) {
        if (await presence() == home) {
          debugPrint(
            'CAMSTEAD_RESULT $label: hub saw ${home ? 'home' : 'away'} '
            'after ${started.elapsed.inSeconds} s',
          );
          return;
        }
        await Future<void>.delayed(const Duration(seconds: 2));
      }
      fail('$label: the hub never saw ${home ? 'home' : 'away'}');
    }

    Future<void> round(String label, PairedHub reachVia) async {
      final here = await geo.here();
      expect(here, isNotNull, reason: 'no location fix');
      await HomeFence(
        hub: reachVia,
        latitude: here!.latitude,
        longitude: here.longitude,
      ).save(prefs);
      await geo.watch(
        hub.id,
        latitude: here.latitude,
        longitude: here.longitude,
        radiusMeters: HomeFence.defaultRadius,
      );
      await expectPresence('$label away', home: false);
      await expectPresence('$label home', home: true);
      await geo.unwatch(hub.id);
    }

    await round('lan', hub);
    if (rendezvousUrl.isNotEmpty) {
      // Nothing listens on port 9: the callback must use the rendezvous.
      await round(
        'rendezvous',
        PairedHub(
          id: hub.id,
          name: hub.name,
          addresses: const [HubAddress('127.0.0.1', 9)],
          fingerprint: hub.fingerprint,
          publicKey: hub.publicKey,
          deviceId: hub.deviceId,
          role: hub.role,
          pairedAt: hub.pairedAt,
        ),
      );
    }
  });
}
