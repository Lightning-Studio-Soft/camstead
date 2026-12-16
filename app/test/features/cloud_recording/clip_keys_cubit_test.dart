import 'dart:math';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/cloud_recording/data/clip_key_store.dart';
import 'package:camstead/features/cloud_recording/data/fake_recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/clip_keys_cubit.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

const _account = '0192d3a4-0000-7000-8000-000000000a01';

/// The effects a run emitted, in order.
Matcher _effects(List<ClipKeysEffect> want) =>
    predicate<List<ClipKeysState>>((states) {
      final got = states.map((s) => s.effect).nonNulls.toList();
      return got.length == want.length &&
          [for (var i = 0; i < got.length; i++) got[i] == want[i]]
              .every((x) => x);
    }, 'effects $want');

/// One phone: its own keychain for keys and codes, the account's cloud.
class _Phone {
  _Phone(this.cloud, {int seed = 1, MemorySecretStore? codes})
    : keys = MemorySecretStore(),
      codeSecrets = codes ?? MemorySecretStore(),
      random = Random(seed);

  final FakeRecordingCloud cloud;
  final MemorySecretStore keys;
  final MemorySecretStore codeSecrets;
  final Random random;
  final sharer = RecordingSharer();
  final sentToHub = <ClipKeyring>[];
  String? account = _account;

  ClipKeyStore get store => ClipKeyStore(keys);
  RecoveryCodes get codes => RecoveryCodes(codeSecrets);

  ClipKeysCubit cubit({bool available = true}) => ClipKeysCubit(
    cloud: cloud,
    store: store,
    codes: codes,
    accountId: () async => account,
    sharer: sharer,
    toHub: (ring) async => sentToHub.add(ring),
    available: available,
    random: random,
  );

  /// Turns encryption on with a new code, saved.
  Future<ClipKeysCubit> turnOn() async {
    final c = cubit();
    await c.load();
    await c.setEnabled(on: true);
    await c.codeSaved();
    return c;
  }
}

/// The keys in the cloud's copy, opened with [code].
Future<ClipKeyring?> _copy(FakeRecordingCloud cloud, RecoveryCode code) async {
  final copy = cloud.clipKeysState;
  if (copy == null) return null;
  final seal = await ClipKeysSeal.derive(code, _account);
  expect(copy.codeKeyId, seal.id);
  final text = await seal.open(copy.sealed);
  return text == null ? null : await ClipKeyring.parse(text);
}

void main() {
  late FakeRecordingCloud cloud;
  late _Phone phone;

  setUp(() {
    cloud = FakeRecordingCloud(clock: testClock);
    phone = _Phone(cloud);
  });

  group('on and off', () {
    blocTest<ClipKeysCubit, ClipKeysState>(
      'off at first: no key in the cloud, none on the phone',
      build: () => phone.cubit(),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.loading, isFalse);
        expect(c.state.on, isFalse);
        expect(c.state.ring, isNull);
        expect(c.state.signedIn, isTrue);
      },
    );

    blocTest<ClipKeysCubit, ClipKeysState>(
      'turning on makes a recovery code and waits for "Saved it", then '
      'seals with a new key whose copy is kept first',
      build: () => phone.cubit(),
      act: (c) async {
        await c.load();
        await c.setEnabled(on: true);
        expect(c.state.codeIsNew, isTrue);
        expect(cloud.keyCalls, isEmpty, reason: 'nothing before Saved it');
        await c.codeSaved();
      },
      expect: () => _effects([ClipKeysEffect.showCode, ClipKeysEffect.enabled]),
      verify: (c) async {
        final ring = c.state.ring!;
        expect(ring.keys, hasLength(1));
        expect(c.state.on, isTrue);
        expect(cloud.clipKeyState!.publicKey, ring.current.publicKey);
        expect(cloud.clipKeyState!.keyId, ring.current.keyId);
        // The copy goes up before the cloud seals with the key.
        expect(cloud.keyCalls, ['copy', 'put ${ring.current.keyId}']);
        final code = (await phone.codes.read(_account))!;
        expect(await _copy(cloud, code), ring);
        expect(await phone.store.read(_account), ring);
        expect(phone.sentToHub.last, ring);
      },
    );

    blocTest<ClipKeysCubit, ClipKeysState>(
      'with the code already on this phone, it turns on at once',
      setUp: () => phone.codes.save(_account, RecoveryCode.generate(Random(5))),
      build: () => phone.cubit(),
      act: (c) async {
        await c.load();
        await c.setEnabled(on: true);
      },
      expect: () => _effects([ClipKeysEffect.enabled]),
    );

    blocTest<ClipKeysCubit, ClipKeysState>(
      'closing the new code without saving it leaves everything off',
      build: () => phone.cubit(),
      act: (c) async {
        await c.load();
        await c.setEnabled(on: true);
        c.codeDismissed();
        await c.codeSaved();
      },
      expect: () => _effects([ClipKeysEffect.showCode]),
      verify: (c) async {
        expect(c.state.on, isFalse);
        expect(c.state.code, isNull);
        expect(cloud.keyCalls, isEmpty);
        expect(await phone.codes.read(_account), isNull);
      },
    );

    test('off: new clips plain again, the keyring stays', () async {
      final c = await phone.turnOn();
      final ring = c.state.ring;
      await c.setEnabled(on: false);
      expect(c.state.effect, ClipKeysEffect.disabled);
      expect(c.state.on, isFalse);
      expect(cloud.clipKeyState, isNull);
      expect(cloud.keyCalls.last, 'delete');
      expect(await phone.store.read(_account), ring);
      // On again: the same key, no new code.
      await c.setEnabled(on: true);
      expect(c.state.effect, ClipKeysEffect.enabled);
      expect(cloud.clipKeyState!.keyId, ring!.current.keyId);
      await c.close();
    });

    blocTest<ClipKeysCubit, ClipKeysState>(
      'signed out: it asks to sign in',
      setUp: () => phone.account = null,
      build: () => phone.cubit(),
      act: (c) async {
        await c.load();
        await c.setEnabled(on: true);
      },
      expect: () => _effects([ClipKeysEffect.needsSignIn]),
    );

    blocTest<ClipKeysCubit, ClipKeysState>(
      'not the hub inside this app: nothing is read',
      build: () => phone.cubit(available: false),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.loading, isFalse);
        expect(c.state.available, isFalse);
      },
    );

    blocTest<ClipKeysCubit, ClipKeysState>(
      'a cloud that fails keeps it off and says why',
      setUp: () => phone.codes.save(_account, RecoveryCode.generate(Random(5))),
      build: () => phone.cubit(),
      act: (c) async {
        await c.load();
        cloud.keyFailure = const AppFailure(FailureKind.offline);
        await c.setEnabled(on: true);
      },
      expect: () => _effects([ClipKeysEffect.failed]),
      verify: (c) {
        expect(c.state.on, isFalse);
        expect(c.state.busy, isNull);
        expect(c.state.effectFailure?.kind, FailureKind.offline);
        expect(c.state.ring, isNotNull, reason: 'kept: it may be in use');
      },
    );
  });

  group('rotate and the key file', () {
    test(
      'New key: new clips use it, the old one stays, the copy too',
      () async {
        final c = await phone.turnOn();
        final first = c.state.ring!.current;
        await c.rotate();
        expect(c.state.effect, ClipKeysEffect.rotated);
        final ring = c.state.ring!;
        expect(ring.keys, hasLength(2));
        expect(ring.keys.first, first);
        expect(ring.current, isNot(first));
        expect(cloud.clipKeyState!.keyId, ring.current.keyId);
        final code = (await phone.codes.read(_account))!;
        expect(await _copy(cloud, code), ring);
        expect(phone.sentToHub.last, ring);
        await c.close();
      },
    );

    test('Save key file shares the keyring as a text file', () async {
      final c = await phone.turnOn();
      await c.saveKeyFile();
      final text = phone.sharer.textFiles[ClipKeysCubit.keyFileName]!;
      expect(text, c.state.ring!.toKeyFile());
      expect(text, startsWith('camstead-clip-keys-v1\n'));
      await c.close();
    });

    test('import merges by key id; the cloud’s key stays current', () async {
      final c = await phone.turnOn();
      final mine = c.state.ring!.current;
      final other = await ClipKeyPair.generate(Random(77));
      final file = ClipKeyring([mine, other]).toKeyFile();
      await c.import(file);
      expect(c.state.effect, ClipKeysEffect.imported);
      expect(c.state.added, 1);
      final ring = c.state.ring!;
      expect(ring.keys.map((k) => k.keyId), [other.keyId, mine.keyId]);
      expect(ring.current, mine, reason: 'what the cloud seals with');
      expect(cloud.clipKeyState!.keyId, mine.keyId, reason: 'unchanged');
      final code = (await phone.codes.read(_account))!;
      expect(await _copy(cloud, code), ring, reason: 'the copy has it too');
      expect(phone.sentToHub.last, ring);
      // The same file again adds nothing; a picture is no key file.
      await c.import(file);
      expect(c.state.effect, ClipKeysEffect.nothingNew);
      await c.import('a picture of a cat');
      expect(c.state.effect, ClipKeysEffect.badFile);
      await c.import(null);
      expect(c.state.ring, ring);
      await c.close();
    });

    test(
      'a key file from the phone that rotated brings its current key',
      () async {
        final first = await phone.turnOn();
        // Another phone of the account (the same synced code) rotated.
        final other = _Phone(cloud, seed: 2, codes: phone.codeSecrets);
        await other.keys.write(
          ClipKeyStore.key(_account),
          first.state.ring!.toKeyFile(),
        );
        final c2 = other.cubit();
        await c2.load();
        await c2.rotate();
        final rotated = c2.state.ring!;
        // A phone with only the first key and no code here (Android, no
        // iCloud Keychain): the file brings the new one.
        final android = _Phone(cloud, seed: 4);
        await android.keys.write(
          ClipKeyStore.key(_account),
          first.state.ring!.toKeyFile(),
        );
        final mine = android.cubit();
        await mine.load();
        expect(mine.state.missingKey, isTrue);
        await mine.import(rotated.toKeyFile());
        expect(mine.state.ring!.current, rotated.current);
        expect(mine.state.missingKey, isFalse);
        await first.close();
        await c2.close();
        await mine.close();
      },
    );

    test('import with no code here keeps the cloud’s copy as it was', () async {
      final keyOnly = await ClipKeyPair.generate(Random(31));
      final c = phone.cubit();
      await c.load();
      await c.import(ClipKeyring([keyOnly]).toKeyFile());
      expect(c.state.effect, ClipKeysEffect.imported);
      expect(c.state.ring, ClipKeyring([keyOnly]));
      expect(cloud.keyCalls, isEmpty);
      expect(phone.sentToHub.single, ClipKeyring([keyOnly]));
      await c.close();
    });
  });

  group('a new phone', () {
    late RecoveryCode code;
    late ClipKeyring ring;

    setUp(() async {
      final first = await phone.turnOn();
      await first.rotate();
      ring = first.state.ring!;
      code = (await phone.codes.read(_account))!;
      await first.close();
    });

    blocTest<ClipKeysCubit, ClipKeysState>(
      'with the code in its keychain (iCloud Keychain): restored at once',
      build: () => _Phone(cloud, seed: 3, codes: phone.codeSecrets).cubit(),
      act: (c) => c.load(),
      expect: () => _effects([ClipKeysEffect.restored]),
      verify: (c) {
        expect(c.state.ring, ring);
        expect(c.state.missingKey, isFalse);
      },
    );

    test('without it, it asks, and the typed code restores', () async {
      final fresh = _Phone(cloud, seed: 3);
      final c = fresh.cubit();
      await c.load();
      expect(c.state.effect, ClipKeysEffect.askCode);
      expect(c.state.canRestore, isTrue);
      // Typed in lower case, in groups, with an O for a 0.
      await c.codeEntered(code.grouped.toLowerCase().replaceAll('0', 'o'));
      expect(c.state.effect, isNull, reason: 'busy cleared after restored');
      expect(c.state.ring, ring);
      expect(await fresh.store.read(_account), ring);
      expect(await fresh.codes.read(_account), code, reason: 'kept here too');
      expect(fresh.sentToHub.last, ring);
      await c.close();
    });

    blocTest<ClipKeysCubit, ClipKeysState>(
      'a wrong code restores nothing',
      build: () => _Phone(cloud, seed: 3).cubit(),
      act: (c) async {
        await c.load();
        await c.codeEntered(RecoveryCode.generate(Random(99)).grouped);
        await c.codeEntered('not a code');
      },
      expect: () => _effects([
        ClipKeysEffect.askCode,
        ClipKeysEffect.wrongCode,
        ClipKeysEffect.wrongCode,
      ]),
      verify: (c) {
        expect(c.state.ring, isNull);
        expect(c.state.canRestore, isTrue);
        expect(c.state.busy, isNull);
      },
    );

    test('the restore row: the keychain’s code, else ask', () async {
      final c = _Phone(cloud, seed: 3).cubit();
      await c.load(prompt: false);
      expect(c.state.effect, isNull, reason: 'no sheet unasked');
      await c.restore();
      expect(c.state.effect, ClipKeysEffect.askCode);
      await c.codeEntered(code.plain);
      expect(c.state.ring, ring);
      await c.close();
    });

    test('turning on again on a new phone uses the account’s keys', () async {
      // Off on the first phone; the copy stays in the cloud.
      await cloud.deleteClipKey();
      final fresh = _Phone(cloud, seed: 3);
      final c = fresh.cubit();
      await c.load();
      expect(c.state.on, isFalse);
      expect(c.state.hasCopy, isTrue);
      await c.setEnabled(on: true);
      expect(
        c.state.effect,
        ClipKeysEffect.askCode,
        reason: 'the account has a code: no new one',
      );
      await c.codeEntered(code.plain);
      expect(c.state.on, isTrue);
      expect(c.state.ring, ring);
      expect(
        cloud.clipKeyState!.keyId,
        ring.current.keyId,
        reason: 'no new key',
      );
      await c.close();
    });

    test('no copy in the cloud: nothing to restore from', () async {
      cloud.clipKeysState = null;
      final c = _Phone(cloud, seed: 3).cubit();
      await c.load();
      expect(c.state.missingKey, isTrue);
      expect(c.state.canRestore, isFalse);
      await c.codeEntered(code.plain);
      expect(c.state.effect, ClipKeysEffect.noCopy);
      await c.close();
    });
  });
}
