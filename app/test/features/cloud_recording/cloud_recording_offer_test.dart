import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_offer.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';

/// A hub that isn't the demo, with the role it was paired for.
class _RealHub extends FakeHubRepository {
  _RealHub(HubRole role)
    : super(clock: testClock, bundle: DiskBundle(), role: role);
  @override
  bool get isDemo => false;
}

/// Who is offered cloud recording on a camera's page: as in Camera settings
/// (the owner with an account, and in Phone only a camera that uploads
/// itself), and in the demo, which has an account of its own.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDown(GetIt.I.reset);

  final cameras = DemoHub.cameras(testNow);
  final uploads = cameras.firstWhere((c) => c.capabilities.selfUpload);
  final doesnt = cameras.firstWhere((c) => !c.capabilities.selfUpload);

  Future<void> account({required bool on}) async {
    if (GetIt.I.isRegistered<Env>()) await GetIt.I.unregister<Env>();
    GetIt.I.registerSingleton<Env>(
      Env(
        name: 'test',
        devMenu: false,
        demoLiveEvents: false,
        cloudUrl: on ? 'https://cloud.example' : '',
      ),
    );
  }

  test('the owner with an account', () async {
    await account(on: true);
    expect(cloudRecordingForHub(_RealHub(HubRole.owner)), isTrue);
    expect(cloudRecordingForCamera(_RealHub(HubRole.owner), doesnt), isTrue);
  });

  test('nobody without an account, and nobody who is not the owner', () async {
    await account(on: false);
    expect(cloudRecordingForHub(_RealHub(HubRole.owner)), isFalse);
    await account(on: true);
    for (final r in [HubRole.admin, HubRole.member, HubRole.viewer]) {
      expect(cloudRecordingForHub(_RealHub(r)), isFalse, reason: r.name);
    }
  });

  test('the demo has its own account', () async {
    await account(on: false);
    expect(cloudRecordingForHub(fakeHub()), isTrue);
    expect(cloudRecordingForHub(fakeHub(role: HubRole.viewer)), isFalse);
  });

  test(
    'in Phone only, a camera that can not upload itself is not offered',
    () async {
      await account(on: true);
      final phone = FakePhoneHub()..hubId = 'phone-hub';
      GetIt.I
        ..unregister<PhoneHub>()
        ..registerSingleton<PhoneHub>(phone);
      await GetIt.I<HubSessions>().addPaired(
        PairedHub(
          id: 'phone-hub',
          name: 'Home',
          addresses: const [],
          fingerprint: fakeB64,
          publicKey: fakeB64,
          deviceId: 'd1',
          role: HubRole.owner,
          pairedAt: testNow,
        ),
        'token',
      );
      final hub = _RealHub(HubRole.owner);
      expect(cloudRecordingForCamera(hub, uploads), isTrue);
      expect(cloudRecordingForCamera(hub, doesnt), isFalse);
      // A hub of the home brings it back.
      phone.home = true;
      expect(cloudRecordingForCamera(hub, doesnt), isTrue);
    },
  );
}
