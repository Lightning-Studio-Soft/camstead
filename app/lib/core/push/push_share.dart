import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

/// iOS shows Camstead's pushes from a Notification Service Extension
/// (`ios/NotificationService`), which can't run Dart. This shares what it
/// needs to say "Person · Garden": the push key's seed, the paired hubs and
/// the words for each kind. A keychain item that only Camstead's app and
/// extension can read, kept on this device (`PushShare.swift` reads it).
class PushShare {
  PushShare(this.secrets);

  /// The keychain group in both targets' entitlements
  /// (`$(AppIdentifierPrefix)com.mycamstead.app.push`, team 365XF65394).
  static const group = '365XF65394.com.mycamstead.app.push';
  static const service = 'camstead.push';
  static const key = 'share';

  /// The real keychain item, after first unlock (alerts arrive while the
  /// phone is locked), never synced.
  factory PushShare.keychain() => PushShare(
    SecureSecretStore(
      const FlutterSecureStorage(
        iOptions: IOSOptions(
          accountName: service,
          groupId: group,
          accessibility: KeychainAccessibility.first_unlock_this_device,
        ),
      ),
    ),
  );

  final SecretStore secrets;

  /// The label a ring's title comes from (`PushShare.swift`).
  static const ringLabel = 'ring';

  /// Where the camera's name goes in a shared sentence (`PushShare.swift`).
  static const cameraSlot = '{camera}';

  static const List<String> kinds = [
    Detection.motion,
    Detection.person,
    Detection.pet,
    Detection.vehicle,
    Detection.visitor,
    Detection.cry,
    Detection.sound,
  ];

  /// No hubs: nothing to decrypt, so nothing is kept. [helpers]: where each
  /// hub's alert pictures wait (ADR 0019); [hidePictures]: App lock's "Hide
  /// pictures on the lock screen" (iOS can't hide them there only, so the
  /// extension adds none); [ringSound]: the ring's sound (ADR 0119);
  /// [noSnooze]: the hubs whose alerts have no "Snooze 1 hour".
  Future<void> write({
    required String seed,
    required List<String> hubIds,
    required AppLocalizations l,
    Map<String, String> helpers = const {},
    bool hidePictures = true,
    String? ringSound,
    List<String> noSnooze = const [],
  }) async {
    if (hubIds.isEmpty) {
      await clear();
      return;
    }
    await secrets.write(
      key,
      jsonEncode({
        'v': 1,
        'seed': seed,
        'hubIds': hubIds,
        // Each kind's word, and a doorbell ring's title (ADR 0023).
        'labels': {
          for (final k in kinds) k: kindLabel(l, k),
          ringLabel: l.doorbellAlert,
        },
        // Each kind's alert title, a sentence with [cameraSlot] where the
        // camera's name goes ("{camera} saw someone"; the owner,
        // 2026-12-05). The extension prefers these to the words.
        'sentences': {
          for (final k in kinds) k: kindSentence(l, null, k, cameraSlot),
          ringLabel: kindSentence(l, null, Detection.visitor, cameraSlot),
        },
        'helpers': helpers,
        'hidePictures': hidePictures,
        // The ring's sound this phone picked (ADR 0119): a file name in the
        // app's Library/Sounds. Absent: iOS's default.
        'ringSound': ?ringSound,
        if (noSnooze.isNotEmpty) 'noSnooze': noSnooze,
      }),
    );
  }

  Future<void> clear() => secrets.delete(key);
}
