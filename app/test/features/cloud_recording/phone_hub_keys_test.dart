import 'dart:math';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/data/clip_key_store.dart';
import 'package:camstead/features/cloud_recording/data/phone_hub_keys.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/until.dart';

const _account = '0192d3a4-0000-7000-8000-000000000a01';

PairedHub _paired(String id, {HubRole role = HubRole.owner}) => PairedHub(
  id: id,
  name: 'Home',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: role,
  pairedAt: testNow,
);

void main() {
  late ClipKeyring ring;
  setUpAll(() async {
    ring = ClipKeyring([
      await ClipKeyPair.generate(Random(1)),
      await ClipKeyPair.generate(Random(2)),
    ]);
  });

  group('the hub inside the app gets the keys', () {
    late AppDatabase db;
    late HubSessions sessions;
    late FakePhoneHub phone;
    late ClipKeyStore store;
    late PhoneHubKeys keys;
    late List<FakeHubRepository> opened;
    String? account;

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      db = AppDatabase.memory();
      opened = [];
      sessions = HubSessions(
        store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
        prefs: await LocalPrefs.open(),
        open:
            (
              hub,
              token, {
              required onAddressChanged,
              required onUnauthorized,
              required onReachChanged,
            }) {
              final r = FakeHubRepository(
                clock: testClock,
                bundle: DiskBundle(),
                role: hub.role,
              );
              opened.add(r);
              return r;
            },
        openDemo: fakeHub,
      );
      phone = FakePhoneHub()..hubId = 'phone-hub';
      store = ClipKeyStore(MemorySecretStore());
      await store.save(_account, ring);
      account = _account;
      keys = PhoneHubKeys(
        sessions: sessions,
        phone: phone,
        store: store,
        accountId: () async => account,
      )..start();
    });
    tearDown(() async {
      keys.dispose();
      sessions.dispose();
      await db.close();
    });

    /// The hub opened last was sent the keys [times] times.
    Future<void> sent(int times) => until(
      () => opened.isNotEmpty && opened.last.cloudRecordingKeysSent >= times,
      reason: 'the keys, sent $times times',
    );

    /// Long enough for anything on its way to have gone.
    Future<void> settle() => pumpEventQueue(times: 50);

    test('when it becomes the active hub, and each time it starts', () async {
      await sessions.addPaired(_paired('phone-hub'), 'token');
      await sent(1);
      final hub = opened.single;
      expect(hub.cloudRecordingKeys, ring.toHub());
      expect(hub.cloudRecordingKeysSent, 1);
      // Something else on the sessions (a rename) sends nothing again.
      await sessions.renamed('phone-hub', 'Flat');
      await settle();
      expect(hub.cloudRecordingKeysSent, 1);
      // Restarted (revive, Use as hub): its memory is empty again.
      await phone.start();
      await sent(2);
      expect(hub.cloudRecordingKeysSent, 2);
    });

    test('never to another hub, the demo, or as a member', () async {
      await sessions.addPaired(_paired('home-hub'), 'token');
      await sessions.startDemo();
      await sessions.addPaired(
        _paired('phone-hub', role: HubRole.member),
        'token',
      );
      await phone.start();
      await settle();
      for (final hub in opened) {
        expect(hub.cloudRecordingKeysSent, 0);
      }
    });

    test('signed out, or no keys: nothing to send', () async {
      account = null;
      await sessions.addPaired(_paired('phone-hub'), 'token');
      await settle();
      expect(opened.single.cloudRecordingKeysSent, 0);
      expect(await keys.send(), isFalse);
    });

    test('again for a clip, only when it holds the key it needs', () async {
      await sessions.addPaired(_paired('phone-hub'), 'token');
      await sent(1);
      expect(await keys.send(needing: 'unknown'), isFalse);
      expect(await keys.send(needing: ring.keys.first.keyId), isTrue);
      expect(opened.single.cloudRecordingKeysSent, 2);
    });
  });

  group('a clip sealed with your key', () {
    late FakeHubRepository hub;
    final clip = CloudClip(
      id: 'r7~sub~2026-10-04~1',
      cameraId: DemoHub.livingId,
      stream: StreamKind.sub,
      kind: CloudClipKind.continuous,
      startedAt: testNow,
      durationMs: 60000,
      sizeBytes: 1000,
    );

    setUp(() => hub = fakeHub()..cloudClipsSealedWith = 'k1');

    CloudClipsCubit build({Future<bool> Function(String)? resend}) =>
        CloudClipsCubit(
          hub,
          cameraId: DemoHub.livingId,
          clock: testClock,
          sharer: RecordingSharer(),
          resendKeys: resend,
        );

    test('without the key: needs_key, with the key it needs', () async {
      final c = build();
      await c.play(clip);
      expect(c.state.needsKey, isTrue);
      expect(c.state.neededKeyId, 'k1');
      expect(c.state.source, isNull);
      expect(c.state.progress, isNull);
      // A key file or the code brought it: the hub has it now.
      await hub.setCloudRecordingKeys(
        const CloudRecordingKeys([CloudRecordingKey(keyId: 'k1', seed: 's')]),
      );
      await c.retry();
      expect(c.state.needsKey, isFalse);
      expect(c.state.source, isNotNull);
      await c.close();
    });

    test('the hub restarted and forgot them: sent again, played', () async {
      final asked = <String>[];
      final c = build(
        resend: (keyId) async {
          asked.add(keyId);
          return (await hub.setCloudRecordingKeys(
            const CloudRecordingKeys([
              CloudRecordingKey(keyId: 'k1', seed: 's'),
            ]),
          )).isOk;
        },
      );
      await c.play(clip);
      expect(asked, ['k1']);
      expect(c.state.source, isNotNull);
      await c.close();
    });

    test('a key this phone doesn’t have either: it says so', () async {
      final c = build(resend: (_) async => false);
      await c.play(clip);
      expect(c.state.needsKey, isTrue);
      await c.close();
    });

    test('the hub’s answer carries the key id', () {
      final f = ErrorBody.fromJson(const {
        'error': {
          'code': 'needs_key',
          'message': 'sealed with another key',
          'details': {'keyId': '7t2IPaCpRRWT3Ao45YP7dw'},
        },
      });
      expect(f.detail, const NeedsKey(keyId: '7t2IPaCpRRWT3Ao45YP7dw'));
      expect(ErrorBody.fromJson(f.toJson()), f);
      expect(
        ErrorBody.fromJson(const {
          'error': {
            'code': 'other',
            'message': '',
            'details': {'keyId': 'x'},
          },
        }).detail,
        isNull,
      );
    });

    test('only the owner gives the hub keys', () async {
      final viewer = fakeHub(role: HubRole.viewer);
      final r = await viewer.setCloudRecordingKeys(ring.toHub());
      expect(r.failureOrNull?.kind, FailureKind.forbidden);
      expect(viewer.cloudRecordingKeys, isNull);
    });
  });

  group('the plan builder in Phone only', () {
    test('says "Encrypted with your key" while the account has one', () async {
      final demo = DemoRecording(testClock);
      Future<PlanBuilderCubit> loaded() async {
        final c = PlanBuilderCubit(
          hub: fakeHub(),
          cloud: demo.cloud,
          purchases: demo.purchases,
          cameraId: DemoHub.livingId,
          selfUpload: true,
        );
        await c.load();
        return c;
      }

      final off = await loaded();
      expect(off.state.encrypted, isFalse);
      await off.close();
      await demo.cloud.setClipKey(
        ClipKeyRequest(publicKey: ring.current.publicKey),
      );
      final on = await loaded();
      expect(on.state.encrypted, isTrue);
      await on.close();
      // With a hub, its own seal applies (CSR1, ADR 0029).
      final hubbed = PlanBuilderCubit(
        hub: fakeHub(),
        cloud: demo.cloud,
        purchases: demo.purchases,
        cameraId: DemoHub.livingId,
      );
      await hubbed.load();
      expect(hubbed.state.encrypted, isFalse);
      await hubbed.close();
    });
  });
}
