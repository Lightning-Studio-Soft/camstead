import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/features/cloud_recording/data/cloud_recording_repository.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../account/account_fakes.dart';

Object? _fixture(String name) => jsonDecode(
  File('../contracts/fixtures/recording/$name').readAsStringSync(),
);

void main() {
  late FakeCloud cloud;
  late FakeAccountRepository account;
  late CloudRecordingRepository repo;

  setUp(() {
    cloud = FakeCloud((r) => (200, _fixture('entitlement.json')));
    account = FakeAccountRepository()..stored = sam;
    repo = CloudRecordingRepository(
      dio: Dio(BaseOptions(baseUrl: 'https://cloud.test'))
        ..httpClientAdapter = cloud,
      account: account,
    );
  });

  test('reads the account’s plans', () async {
    final r = await repo.plans();
    final e = r.valueOrNull!;
    expect(e.cameras.length, 3);
    expect(e.product, 'recording.tier.1499');
    expect(cloud.requests.single.path, '/v1/recording');
  });

  test('saves a camera’s plan at its hub and camera', () async {
    final request = RecordingCameraRequest.fromJson(
      (_fixture('camera_request.json')! as Map).cast(),
    );
    await repo.put('hub/1', 'cam 1', request);
    final sent = cloud.requests.single;
    expect(sent.method, 'PUT');
    expect(sent.path, '/v1/recording/cameras/hub%2F1/cam%201');
    expect(sent.data, request.toJson());
    expect(
      (sent.data as Map)['streams'],
      hasLength(2),
      reason: 'HD and Standard',
    );
    await repo.remove('hub', 'cam');
    expect(cloud.requests.last.method, 'DELETE');
  });

  test('leaves a camera out of the bundle at its hub and camera', () async {
    await repo.setCovered('hub/1', 'cam 1', off: true);
    final sent = cloud.requests.single;
    expect(sent.method, 'PUT');
    expect(sent.path, '/v1/recording/covered/hub%2F1/cam%201');
    expect(sent.data, {'off': true});
  });

  test('signed out: nothing is sent', () async {
    account.stored = null;
    final r = await repo.plans();
    expect(r.failureOrNull?.code, RecordingErrors.signedOut);
    expect(cloud.requests, isEmpty);
  });

  test('the cloud’s refusals keep their codes', () async {
    for (final (status, code) in [
      (403, RecordingErrors.notHubOwner),
      (409, RecordingErrors.tooLarge),
      (503, RecordingErrors.unavailable),
    ]) {
      cloud.handler = (r) => (
        status,
        {
          'error': {'code': code, 'message': 'no'},
        },
      );
      final r = await repo.put(
        'h',
        'c',
        const RecordingCameraRequest(
          name: 'x',
          streams: [
            StreamPlan(
              stream: StreamKind.sub,
              record: RecordWhat.events,
              retentionDays: 7,
            ),
          ],
          usage: CameraUsage.defaults,
        ),
      );
      expect(r.failureOrNull?.code, code);
      expect(r.failureOrNull?.status, status);
    }
  });

  group('encrypted with your key (ADR 0035)', () {
    test('the clip key: read, set, and off', () async {
      cloud.handler = (r) => (200, _fixture('clip_key.json'));
      final key = (await repo.clipKey()).valueOrNull!;
      expect(key.keyId, '7t2IPaCpRRWT3Ao45YP7dw');
      expect(cloud.requests.last.path, '/v1/recording/clip-key');
      final set = await repo.setClipKey(
        const ClipKeyRequest(
          publicKey: 'j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8',
        ),
      );
      expect(set.valueOrNull, key);
      expect(cloud.requests.last.method, 'PUT');
      expect(cloud.requests.last.data, {
        'publicKey': 'j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8',
      });
      cloud.handler = (r) => (204, null);
      expect((await repo.deleteClipKey()).isOk, isTrue);
      expect(cloud.requests.last.method, 'DELETE');
    });

    test('off is a 404: no key, no copy', () async {
      cloud.handler = (r) => (
        404,
        {
          'error': {'code': 'not_found', 'message': 'off'},
        },
      );
      expect((await repo.clipKey()).isOk, isTrue);
      expect((await repo.clipKey()).valueOrNull, isNull);
      expect((await repo.clipKeys()).valueOrNull, isNull);
      expect((await repo.clipKeys()).isOk, isTrue);
      expect((await repo.deleteClipKey()).isOk, isTrue, reason: 'already off');
      final put = await repo.setClipKey(const ClipKeyRequest(publicKey: 'k'));
      expect(put.failureOrNull?.status, 404, reason: 'a set is never "off"');
    });

    test('the sealed copy goes up and comes back as it is', () async {
      cloud.handler = (r) => (204, null);
      const request = ClipKeysRequest(sealed: 'c2VhbGVk', codeKeyId: 'aWQ');
      expect((await repo.putClipKeys(request)).isOk, isTrue);
      expect(cloud.requests.last.path, '/v1/recording/clip-keys');
      expect(cloud.requests.last.method, 'PUT');
      expect(cloud.requests.last.data, request.toJson());
      cloud.handler = (r) => (200, _fixture('clip_keys.json'));
      final copy = (await repo.clipKeys()).valueOrNull!;
      expect(copy.codeKeyId, 'b3BhcXVlIHRvIHRoZSBjbG91ZA');
    });

    test('signed out, nothing about keys is sent', () async {
      account.stored = null;
      expect(
        (await repo.clipKey()).failureOrNull?.code,
        RecordingErrors.signedOut,
      );
      expect(
        (await repo.putClipKeys(
          const ClipKeysRequest(sealed: 's', codeKeyId: 'c'),
        )).failureOrNull?.code,
        RecordingErrors.signedOut,
      );
      expect(cloud.requests, isEmpty);
    });
  });
}
