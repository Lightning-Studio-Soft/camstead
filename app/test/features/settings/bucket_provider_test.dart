import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/features/settings/domain/bucket_provider.dart';
import 'package:camstead/features/settings/presentation/cubit/clip_storage_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

void main() {
  group('BucketProvider', () {
    test('knows a service by its endpoint', () {
      expect(BucketProvider.of(''), BucketProvider.aws);
      expect(
        BucketProvider.of('https://s3.eu-west-1.amazonaws.com'),
        BucketProvider.aws,
      );
      expect(
        BucketProvider.of('https://0a1b2c.r2.cloudflarestorage.com'),
        BucketProvider.r2,
      );
      expect(
        BucketProvider.of('https://s3.us-west-004.backblazeb2.com'),
        BucketProvider.b2,
      );
      expect(
        BucketProvider.of('https://s3.eu-central-1.wasabisys.com'),
        BucketProvider.wasabi,
      );
      expect(BucketProvider.of('http://nas.local:9000'), BucketProvider.other);
    });

    test('builds endpoints from what each console shows', () {
      expect(BucketProvider.aws.endpoint(region: 'us-east-1'), '');
      expect(
        BucketProvider.r2.endpoint(account: '0a1b2c'),
        'https://0a1b2c.r2.cloudflarestorage.com',
      );
      expect(
        BucketProvider.b2.endpoint(region: 'us-west-004'),
        'https://s3.us-west-004.backblazeb2.com',
      );
      expect(
        BucketProvider.wasabi.endpoint(region: 'us-east-1'),
        'https://s3.us-east-1.wasabisys.com',
      );
      expect(BucketProvider.r2.endpoint(), '', reason: 'no account yet');
      expect(
        BucketProvider.accountOf('https://0a1b2c.r2.cloudflarestorage.com'),
        '0a1b2c',
      );
      expect(BucketProvider.accountOf('https://s3.amazonaws.com'), '');
    });

    test('each service says what it still needs', () {
      expect(BucketProvider.aws.ready(endpoint: '', region: ''), isFalse);
      expect(
        BucketProvider.aws.ready(endpoint: '', region: 'us-east-1'),
        isTrue,
      );
      expect(BucketProvider.r2.ready(endpoint: '', region: 'auto'), isFalse);
      expect(BucketProvider.b2.ready(endpoint: '', region: ''), isFalse);
    });
  });

  group('ClipStorageCubit full disk', () {
    test('shows the disk and saves what to do when it fills', () async {
      final hub = fakeHub();
      final c = ClipStorageCubit(hub);
      await c.load();
      expect(c.state.disk, isNotNull, reason: 'GET /v1/storage');
      expect(c.state.draft!.whenFull, WhenFull.deleteOldest);
      expect(c.state.draft!.keepFreePercent, 10);
      c
        ..setWhenFull(WhenFull.stopRecording)
        ..setKeepFree(20);
      expect(c.state.dirty, isTrue);
      await c.save();
      expect(c.state.effect, ClipStorageEffect.saved);
      final saved = (await hub.storageTarget()).valueOrNull!;
      expect(
        (saved.whenFull, saved.keepFreePercent),
        (WhenFull.stopRecording, 20),
      );
      expect(c.state.dirty, isFalse);
      await c.close();
    });
  });

  group('ClipStorageCubit services', () {
    test('Cloudflare R2: an account id makes the endpoint', () async {
      final c = ClipStorageCubit(fakeHub());
      await c.load();
      c
        ..setKind(TargetKind.bucket)
        ..setProvider(BucketProvider.r2)
        ..setBucketField(BucketField.bucket, 'clips');
      expect(c.state.provider, BucketProvider.r2);
      var b = c.state.draft!.target as BucketTarget;
      expect((b.endpoint, b.region), ('', 'auto'));
      expect(c.state.ready, isFalse, reason: 'no account id yet');
      c.setBucketField(BucketField.account, ' 0a1b2c ');
      b = c.state.draft!.target as BucketTarget;
      expect(b.endpoint, 'https://0a1b2c.r2.cloudflarestorage.com');
      expect(c.state.ready, isTrue);
      await c.close();
    });

    test('Backblaze B2 and Wasabi: the region makes the endpoint', () async {
      final c = ClipStorageCubit(fakeHub());
      await c.load();
      c
        ..setKind(TargetKind.bucket)
        ..setProvider(BucketProvider.b2)
        ..setBucketField(BucketField.bucket, 'clips');
      expect(c.state.ready, isFalse, reason: 'B2 has no default region');
      c.setBucketField(BucketField.region, 'us-west-004');
      var b = c.state.draft!.target as BucketTarget;
      expect(b.endpoint, 'https://s3.us-west-004.backblazeb2.com');
      expect(c.state.ready, isTrue);

      c.setProvider(BucketProvider.wasabi);
      b = c.state.draft!.target as BucketTarget;
      expect(
        (b.region, b.endpoint),
        ('us-east-1', 'https://s3.us-east-1.wasabisys.com'),
      );
      expect(b.bucket, 'clips', reason: 'the bucket name stays');

      c.setProvider(BucketProvider.aws);
      b = c.state.draft!.target as BucketTarget;
      expect((b.region, b.endpoint), ('us-east-1', ''));
      await c.close();
    });

    test('Other: its own endpoint; nothing saves until ready', () async {
      final c = ClipStorageCubit(fakeHub());
      await c.load();
      c
        ..setKind(TargetKind.bucket)
        ..setProvider(BucketProvider.other)
        ..setBucketField(BucketField.bucket, 'clips');
      expect(c.state.ready, isFalse);
      await c.save();
      expect(c.state.effect, isNull, reason: 'save waited');
      c.setBucketField(BucketField.endpoint, 'http://nas.local:9000');
      expect(c.state.ready, isTrue);
      expect(BucketProvider.of('http://nas.local:9000'), c.state.provider);
      await c.close();
    });
  });
}
