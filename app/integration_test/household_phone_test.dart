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

/// One phone of a household (`docs/qa/2026-10-09-household/household_qa.sh`
/// runs two). It pairs as PHONE_NAME, shares its presence, draws its geofence
/// at home, and stays until the owner turns the household rule off. The host
/// moves the phone and checks the hub's mode. Reports come from the
/// geofence callback in the plugin's background engine, as on a real phone.
const pairUri = String.fromEnvironment('PAIR_URI');
const hubHost = String.fromEnvironment('HUB_HOST', defaultValue: '10.0.2.2');
const phoneName = String.fromEnvironment('PHONE_NAME', defaultValue: 'Phone');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'a household phone',
    timeout: const Timeout(Duration(minutes: 20)),
    (tester) async {
      final link = PairLink.parse(pairUri);
      final address = HubAddress(hubHost, link.addresses.first.port);
      final secrets = SecureSecretStore();
      final identity = DeviceIdentity(secrets: secrets);
      final pairing = HubClient(address: address, pin: link.fingerprint);
      final paired = await pairing.post(
        '/v1/pair',
        PairRequest(
          code: link.code,
          deviceName: phoneName,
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
        await direct.send('DELETE', '/v1/devices/${hub.deviceId}');
        direct.close();
      });
      await secrets.write(HubStore.tokenKey(hub.id), result.token);
      await prefs.setBool(PresenceReporter.shareKey(hub.id), value: true);

      step('grant');
      for (
        var i = 0;
        i < 60 && !await Permission.locationAlways.isGranted;
        i++
      ) {
        await Future<void>.delayed(const Duration(seconds: 1));
      }
      expect(await Permission.locationAlways.isGranted, isTrue);
      // The emulator only evaluates geofences while something reads location.
      final positions = Geolocator.getPositionStream(
        locationSettings: const LocationSettings(distanceFilter: 0),
      ).listen((_) {});
      addTearDown(positions.cancel);

      // At home: share, then draw the circle where the hub answers.
      // The emulator's network can drop a connection right after a
      // permission grant: try a few times.
      var shared = await direct.send(
        'PUT',
        '/v1/devices/current/presence',
        body: const PresenceRequest(home: true).toJson(),
      );
      for (var i = 0; i < 4 && !shared.isOk; i++) {
        debugPrint('share failed (${shared.failureOrNull?.message}); again');
        await Future<void>.delayed(const Duration(seconds: 2));
        shared = await direct.send(
          'PUT',
          '/v1/devices/current/presence',
          body: const PresenceRequest(home: true).toJson(),
        );
      }
      expect(shared.isOk, isTrue, reason: '${shared.failureOrNull}');
      final here = await geo.here();
      expect(here, isNotNull, reason: 'no location fix');
      await HomeFence(
        hub: hub,
        latitude: here!.latitude,
        longitude: here.longitude,
      ).save(prefs);
      await geo.watch(
        hub.id,
        latitude: here.latitude,
        longitude: here.longitude,
        radiusMeters: HomeFence.defaultRadius,
      );
      step('ready');

      // Until the owner switches the household rule off.
      final started = DateTime.now();
      while (DateTime.now().difference(started) < const Duration(minutes: 18)) {
        await Future<void>.delayed(const Duration(seconds: 3));
        final auto = await direct.get(
          '/v1/mode/automation',
          ModeAutomation.fromJson,
        );
        if (auto.valueOrNull?.presence == false) {
          step('done');
          return;
        }
      }
      fail('the owner never ended the run');
    },
  );
}
