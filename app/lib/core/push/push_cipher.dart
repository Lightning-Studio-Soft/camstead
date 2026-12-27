import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/push/push_picture.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:clock/clock.dart';
import 'package:cryptography/cryptography.dart';

/// The device's push key is separate from its Ed25519 pairing identity.
/// No server credential ever belongs in this store or the app binary.
class PushCipher {
  PushCipher(this.secrets, {required this.clock});
  static const seedKey = 'device.x25519.push.seed';
  final SecretStore secrets;
  final Clock clock;
  Future<SimpleKeyPair>? _pending;

  Future<SimpleKeyPair> _keys() => _pending ??= () async {
    final stored = await secrets.read(seedKey);
    final algorithm = X25519();
    if (stored != null) {
      return await algorithm.newKeyPairFromSeed(DeviceIdentity.unb64(stored));
    }
    final pair = await algorithm.newKeyPair();
    await secrets.write(
      seedKey,
      DeviceIdentity.b64(await pair.extractPrivateKeyBytes()),
    );
    return pair;
  }();

  Future<String> publicKey() async =>
      DeviceIdentity.b64((await (await _keys()).extractPublicKey()).bytes);

  /// The key's seed (base64url), for the iOS notification extension
  /// (`PushShare`); made on first use.
  Future<String> seed() async {
    await _keys();
    return (await secrets.read(seedKey))!;
  }

  /// Opens push v1's sealing (`ephemeral X25519 key || nonce ||
  /// ciphertext || Poly1305 tag`) with HKDF `info` (a hub id for pushes,
  /// `camstead-join:<request id>` for a join request's invite). Null when it
  /// isn't for this phone's key, or is malformed or oversized.
  Future<List<int>?> open(String ciphertext, {required String info}) async {
    try {
      if (ciphertext.length > 8192) return null;
      final bytes = DeviceIdentity.unb64(ciphertext);
      if (bytes.length < 60) return null;
      final shared = await X25519().sharedSecretKey(
        keyPair: await _keys(),
        remotePublicKey: SimplePublicKey(
          bytes.sublist(0, 32),
          type: KeyPairType.x25519,
        ),
      );
      final key = await _sealingKey(shared, info);
      return await Chacha20.poly1305Aead().decrypt(
        SecretBox(
          bytes.sublist(44, bytes.length - 16),
          nonce: bytes.sublist(32, 44),
          mac: Mac(bytes.sublist(bytes.length - 16)),
        ),
        secretKey: key,
      );
    } on Object {
      // Do not log payloads, tokens, keys, or plaintext error details.
      return null;
    }
  }

  /// Seals a join request's invite to the asker's [publicKey], as [openInvite]
  /// opens it (contracts/homes.md §2a). Null when the key isn't one.
  static Future<String?> sealInvite(
    String uri,
    String requestId,
    String publicKey,
  ) async {
    try {
      final theirs = DeviceIdentity.unb64(publicKey);
      if (theirs.length != 32) return null;
      final x25519 = X25519();
      // Used once, so the nonce can't repeat under its key.
      final ephemeral = await x25519.newKeyPair();
      final key = await _sealingKey(
        await x25519.sharedSecretKey(
          keyPair: ephemeral,
          remotePublicKey: SimplePublicKey(theirs, type: KeyPairType.x25519),
        ),
        'camstead-join:$requestId',
      );
      final cipher = Chacha20.poly1305Aead();
      final box = await cipher.encrypt(
        utf8.encode(uri),
        secretKey: key,
        nonce: cipher.newNonce(),
      );
      return DeviceIdentity.b64([
        ...(await ephemeral.extractPublicKey()).bytes,
        ...box.nonce,
        ...box.cipherText,
        ...box.mac.bytes,
      ]);
    } on Object {
      return null;
    }
  }

  static Future<SecretKey> _sealingKey(SecretKey shared, String info) =>
      Hkdf(hmac: Hmac.sha256(), outputLength: 32).deriveKey(
        secretKey: shared,
        nonce: utf8.encode('camstead-push-v1'),
        info: utf8.encode(info),
      );

  /// A push's plaintext from [hubId], or null.
  Future<Json?> _plaintext(String ciphertext, String hubId) async {
    final plain = await open(ciphertext, info: hubId);
    if (plain == null) return null;
    try {
      final json = asJson(jsonDecode(utf8.decode(plain)));
      return json['v'] == 1 && json['hubId'] == hubId ? json : null;
    } on Object {
      return null;
    }
  }

  /// v1: ephemeral X25519 key || nonce || ciphertext || Poly1305 tag.
  /// Bad, oversized, wrong-hub and undecryptable messages are ignored, and
  /// so are events more than 15 minutes from now unless [anyAge] (opening
  /// an alert that was shown earlier).
  Future<PushEvent?> decrypt(
    String ciphertext,
    String hubId, {
    bool anyAge = false,
  }) async {
    try {
      final json = await _plaintext(ciphertext, hubId);
      if (json == null || json['kind'] != 'event') return null;
      final event = HubEvent.fromJson(asJson(json['event']));
      if (!anyAge &&
          clock.now().difference(event.startedAt).abs() >
              const Duration(minutes: 15)) {
        return null;
      }
      final name = json['cameraName'] as String;
      if (name.length > 200) return null;
      return PushEvent(
        hubId: hubId,
        event: event,
        cameraName: name,
        picture: PushPicture.fromJson(json['picture']),
        ring: PushRing.fromJson(json['ring']),
        caption: switch (json['caption']) {
          final String c when c.trim().isNotEmpty && c.length <= 500 =>
            c.trim(),
          _ => null,
        },
      );
    } on Object {
      return null;
    }
  }

  /// A notice from the hub (`kind: notice`, push.md → Notices): someone
  /// rejoined as owner. Same age rule as events.
  Future<PushNotice?> notice(
    String ciphertext,
    String hubId, {
    bool anyAge = false,
  }) async {
    try {
      final json = await _plaintext(ciphertext, hubId);
      if (json == null || json['kind'] != 'notice') return null;
      final at = parseTime(json['at']);
      if (!anyAge &&
          clock.now().difference(at).abs() > const Duration(minutes: 15)) {
        return null;
      }
      final name = json['deviceName'] as String? ?? '';
      if (name.length > 200) return null;
      return PushNotice(
        hubId: hubId,
        notice: json['notice'] as String? ?? '',
        deviceName: name,
        at: at,
      );
    } on Object {
      return null;
    }
  }

  /// A join request's invite (contracts/homes.md §3): the `camstead://pair`
  /// link the owner's hub sealed to this phone's key, or null.
  Future<String?> openInvite(String sealed, String requestId) async {
    final plain = await open(sealed, info: 'camstead-join:$requestId');
    if (plain == null) return null;
    try {
      return utf8.decode(plain);
    } on FormatException {
      return null;
    }
  }
}

/// What a hub told its owners and admins (`kind: notice`).
class PushNotice {
  const PushNotice({
    required this.hubId,
    required this.notice,
    required this.deviceName,
    required this.at,
  });

  /// `rejoined`: [deviceName] rejoined as owner from the home network.
  static const rejoined = 'rejoined';

  /// `memberRejoined`: [deviceName] is someone of the home's new phone,
  /// back by signing in (ADR 0126).
  static const memberRejoined = 'memberRejoined';

  /// `automation`: an automation ran ([deviceName] is its name; ADR 0038).
  static const automation = 'automation';

  /// `pairRequest`: [deviceName] scanned the hub's code and asks to join
  /// (ADR 0107).
  static const pairRequest = 'pairRequest';

  /// `test`: this phone asked for a test alert (the setup guide).
  static const test = 'test';

  final String hubId;
  final String notice;
  final String deviceName;
  final DateTime at;
}

class PushEvent {
  const PushEvent({
    required this.hubId,
    required this.event,
    required this.cameraName,
    this.picture,
    this.ring,
    this.caption,
  });
  final String hubId;
  final HubEvent event;
  final String cameraName;

  /// Cloud AI's description, when it came back in time (ADR 0116 §5).
  final String? caption;

  /// The alert's title: the event as a sentence with the camera as its
  /// subject ("Front Door saw someone"; a ring: "Someone rang Front Door").
  String title(AppLocalizations l) => ring != null
      ? kindSentence(l, null, Detection.visitor, cameraName)
      // An alert outlives the event: "saw", never "sees now".
      : kindSentence(l, event.aiLabel, event.kind, cameraName);

  /// The alert's text: what happened when known (Cloud AI's caption, else
  /// the hub's), else nothing: the title already names the camera.
  String get body => caption ?? event.ai?.caption ?? '';

  /// Where its picture waits, when the hub left one (ADR 0019).
  final PushPicture? picture;

  /// A doorbell ring, not an ordinary alert (ADR 0023).
  final PushRing? ring;
}

/// How a doorbell ring reaches this phone (`"ring"` in the push,
/// contracts/push.md → Doorbell rings).
class PushRing {
  const PushRing({this.quiet = false});

  /// Null unless the push is a ring.
  static PushRing? fromJson(Object? j) =>
      j is Map<String, dynamic> ? PushRing(quiet: j['quiet'] == true) : null;

  /// In this phone's quiet hours: listed, with no sound.
  final bool quiet;
}
