import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:cryptography/cryptography.dart';
import 'package:flutter_test/flutter_test.dart';

Json _vector() => asJson(
  jsonDecode(
    File('../contracts/fixtures/recording/sealed_to_key.json')
        .readAsStringSync(),
  ),
);

List<int> _b(String s) => DeviceIdentity.unb64(s);

/// Opens a `CSA1` clip (contracts/recording.md → The ingest), written here
/// from the contract alone so it checks the Rust sealer independently:
/// `"CSA1" | chunkSize u32 BE | keyId (16) | ephemeral public (32) | salt
/// (16) | chunks`, `fileKey = HKDF-SHA256(X25519(seed, ephemeral), salt,
/// "camstead-clips-v1" || ephemeral || recipient)`, ChaCha20-Poly1305 per
/// chunk with nonce `0^7 | index u32 BE | last`, AAD the object key.
Future<List<int>> _openCsa1(
  List<int> sealed, {
  required List<int> seed,
  required String objectKey,
}) async {
  final data = ByteData.sublistView(Uint8List.fromList(sealed));
  expect(ascii.decode(sealed.sublist(0, 4)), 'CSA1');
  final chunk = data.getUint32(4);
  final ephemeral = sealed.sublist(24, 56);
  final salt = sealed.sublist(56, 72);
  final pair = await X25519().newKeyPairFromSeed(seed);
  final recipient = (await pair.extractPublicKey()).bytes;
  final shared = await X25519().sharedSecretKey(
    keyPair: pair,
    remotePublicKey: SimplePublicKey(ephemeral, type: KeyPairType.x25519),
  );
  final fileKey = await Hkdf(hmac: Hmac.sha256(), outputLength: 32).deriveKey(
    secretKey: shared,
    nonce: salt,
    info: [...utf8.encode('camstead-clips-v1'), ...ephemeral, ...recipient],
  );
  final body = sealed.sublist(72);
  final out = <int>[];
  final step = chunk + 16;
  for (var i = 0, at = 0; at < body.length; i++, at += step) {
    final end = min(at + step, body.length);
    final last = end == body.length;
    final part = body.sublist(at, end);
    final nonce = Uint8List(12);
    ByteData.sublistView(nonce).setUint32(7, i);
    nonce[11] = last ? 1 : 0;
    out.addAll(
      await Chacha20.poly1305Aead().decrypt(
        SecretBox(
          part.sublist(0, part.length - 16),
          nonce: nonce,
          mac: Mac(part.sublist(part.length - 16)),
        ),
        secretKey: fileKey,
        aad: utf8.encode(objectKey),
      ),
    );
  }
  return out;
}

void main() {
  group('the contract’s vector (sealed_to_key.json)', () {
    final v = _vector();

    test('the seed gives its public key and key id', () async {
      final pair = (await ClipKeyPair.fromSeed(v['seed'] as String))!;
      expect(pair.publicKey, v['publicKey']);
      expect(pair.keyId, v['keyId']);
      expect(pair.seed, v['seed'], reason: 'the raw seed, as given');
      expect(
        await ClipKeyPair.keyIdOf(_b(v['publicKey'] as String)),
        v['keyId'],
      );
    });

    test('the sealed clip opens in Dart with the contract’s steps', () async {
      final sealed = _b(v['sealed'] as String);
      final ephemeral = await ClipKeyPair.fromSeed(
        v['ephemeralSeed'] as String,
      );
      // The header names the recipient's key, the ephemeral key and the salt.
      expect(DeviceIdentity.b64(sealed.sublist(8, 24)), v['keyId']);
      expect(DeviceIdentity.b64(sealed.sublist(24, 56)), ephemeral!.publicKey);
      expect(DeviceIdentity.b64(sealed.sublist(56, 72)), v['salt']);
      expect(
        ByteData.sublistView(Uint8List.fromList(sealed)).getUint32(4),
        v['chunkSize'],
      );
      final plain = await _openCsa1(
        sealed,
        seed: _b(v['seed'] as String),
        objectKey: v['objectKey'] as String,
      );
      expect(utf8.decode(plain), v['plain']);
    });

    test('it opens only where it was stored, and only with its key', () async {
      final sealed = _b(v['sealed'] as String);
      final seed = _b(v['seed'] as String);
      final key = v['objectKey'] as String;
      await expectLater(
        _openCsa1(
          sealed,
          seed: seed,
          objectKey: key.replaceFirst('r7/', 'r1/'),
        ),
        throwsA(isA<SecretBoxAuthenticationError>()),
      );
      // Not bit 0 of byte 0: X25519 clamps it away (app/AGENTS.md Traps).
      final other = [...seed]..[5] ^= 0x40;
      await expectLater(
        _openCsa1(sealed, seed: other, objectKey: key),
        throwsA(isA<SecretBoxAuthenticationError>()),
      );
      // Dropping the last chunk (a truncated upload) fails too.
      await expectLater(
        _openCsa1(
          sealed.sublist(0, sealed.length - 22),
          seed: seed,
          objectKey: key,
        ),
        throwsA(isA<SecretBoxAuthenticationError>()),
      );
    });
  });

  group('key pairs', () {
    test('a new pair keeps its raw seed and opens to the same key', () async {
      final a = await ClipKeyPair.generate(Random(1));
      final again = await ClipKeyPair.fromSeed(a.seed);
      expect(again, a);
      expect(_b(a.seed), hasLength(32));
      expect(a.keyId, hasLength(22), reason: '16 bytes, base64url, no padding');
      expect(a.seed, isNot(contains('=')));
      expect('$a', isNot(contains(a.seed)), reason: 'never printed');
    });

    test('a seed that isn’t 32 bytes of base64url is refused', () async {
      expect(await ClipKeyPair.fromSeed('short'), isNull);
      expect(await ClipKeyPair.fromSeed('not base64!'), isNull);
    });
  });

  group('the keyring and its key file', () {
    late ClipKeyPair a;
    late ClipKeyPair b;
    late ClipKeyPair c;
    setUpAll(() async {
      final r = Random(2);
      a = await ClipKeyPair.generate(r);
      b = await ClipKeyPair.generate(r);
      c = await ClipKeyPair.generate(r);
    });

    test(
      'the file is the header, then one line per key, oldest first',
      () async {
        final ring = ClipKeyring([a, b]);
        expect(
          ring.toKeyFile(),
          'camstead-clip-keys-v1\n'
          '${a.keyId} ${a.seed}\n'
          '${b.keyId} ${b.seed}\n',
        );
        expect(ring.current, b);
        expect(await ClipKeyring.parse(ring.toKeyFile()), ring);
      },
    );

    test('reading ignores blank lines, CRLF and spaces', () async {
      final text =
          '\r\n camstead-clip-keys-v1 \r\n\r\n${a.keyId}   ${a.seed}\r\n';
      expect(await ClipKeyring.parse(text), ClipKeyring([a]));
    });

    test(
      'a wrong header, a bad line or a mismatched id is no key file',
      () async {
        for (final text in [
          '',
          'camstead-clip-keys-v1\n',
          'camstead-clip-keys-v2\n${a.keyId} ${a.seed}\n',
          'camstead-clip-keys-v1\n${a.keyId}\n',
          'camstead-clip-keys-v1\n${b.keyId} ${a.seed}\n',
          'camstead-clip-keys-v1\n${a.keyId} ${a.seed} extra\n',
          'a picture of a cat',
        ]) {
          expect(await ClipKeyring.parse(text), isNull, reason: text);
        }
      },
    );

    test('merging adds keys by id and keeps the current one', () async {
      final mine = ClipKeyring([a, b]);
      final theirs = ClipKeyring([a, c]);
      expect(mine.newIn(theirs), 1);
      final merged = mine.merge(theirs);
      expect(merged.keys, [a, c, b]);
      expect(merged.current, b);
      expect(mine.merge(ClipKeyring([b])), mine);
      expect(ClipKeyring.merged(null, theirs), theirs);
      expect(merged.withCurrent(c.keyId).current, c);
      expect(merged.withCurrent('unknown'), merged);
      expect(mine.add(c).current, c);
    });

    test('the hub gets every key id and seed', () {
      final hub = ClipKeyring([a, b]).toHub().toJson();
      expect(hub, {
        'keys': [
          {'keyId': a.keyId, 'seed': a.seed},
          {'keyId': b.keyId, 'seed': b.seed},
        ],
      });
    });
  });

  group('the cloud’s copy', () {
    final code = RecoveryCode.fromBytes(List.generate(20, (i) => i * 7));
    const account = '0192d3a4-0000-7000-8000-000000000a01';

    test('K is HKDF-SHA256 of the code’s 32 characters, empty salt, '
        'info "camstead-clip-keys-v1" || accountId', () async {
      final seal = await ClipKeysSeal.derive(code, account);
      // RFC 5869 by hand: an empty salt is HashLen zero bytes.
      final hmac = Hmac.sha256();
      final prk = await hmac.calculateMac(
        utf8.encode(code.plain),
        secretKey: SecretKey(List.filled(32, 0)),
      );
      final okm = await hmac.calculateMac([
        ...utf8.encode('camstead-clip-keys-v1$account'),
        1,
      ], secretKey: SecretKey(prk.bytes));
      final digest = await Sha256().hash(okm.bytes);
      expect(seal.id, DeviceIdentity.b64(digest.bytes.sublist(0, 16)));
      expect(code.plain, hasLength(32));
      expect(code.plain, code.plain.toUpperCase());
    });

    // Checked with OpenSSL too (2026-10-14): `openssl kdf -keylen 32
    // -kdfopt digest:SHA256 -kdfopt key:<code> -kdfopt
    // info:camstead-clip-keys-v1<account> HKDF` gives K = 76ACB167…F49B8B5B,
    // whose id this is.
    test('a pinned vector (only phones read the copy)', () async {
      final seal = await ClipKeysSeal.derive(code, account);
      expect(code.plain, '003GW58W4CN32E1Z8S6N8PV2D5R7EZM5');
      expect(seal.id, 'HJs0VesOcduEu_4sm5OoIw');
    });

    test('sealed with a random nonce, opened by the same code only', () async {
      final seal = await ClipKeysSeal.derive(code, account);
      const file = 'camstead-clip-keys-v1\n';
      final sealed = await seal.seal(file, Random(3));
      final bytes = _b(sealed);
      expect(bytes, hasLength(12 + file.length + 16));
      expect(await seal.open(sealed), file);
      expect(await seal.seal(file, Random(4)), isNot(sealed));
      final otherCode = await ClipKeysSeal.derive(
        RecoveryCode.fromBytes(List.generate(20, (i) => i * 7 + 1)),
        account,
      );
      expect(otherCode.id, isNot(seal.id));
      expect(await otherCode.open(sealed), isNull);
      final otherAccount = await ClipKeysSeal.derive(code, 'someone-else');
      expect(otherAccount.id, isNot(seal.id));
      expect(await otherAccount.open(sealed), isNull);
      expect(await seal.open('garbage'), isNull);
    });
  });
}
