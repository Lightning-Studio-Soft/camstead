import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/push/push_share.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final fixture = (jsonDecode(
    File('../contracts/fixtures/push/ios_share.json').readAsStringSync(),
  ) as Map).cast<String, dynamic>()..remove('_comment');

  test('shares the key, the hubs, their helpers and the words with the '
      'extension', () async {
    final secrets = MemorySecretStore();
    final share = PushShare(secrets);
    await share.write(
      seed: fixture['seed'] as String,
      hubIds: (fixture['hubIds'] as List).cast<String>(),
      l: AppLocalizationsEn(),
      helpers: (fixture['helpers'] as Map).cast<String, String>(),
      hidePictures: false,
      ringSound: fixture['ringSound'] as String,
    );
    expect(jsonDecode(secrets.values[PushShare.key]!), fixture);
  });

  test('no hub left: nothing is kept', () async {
    final secrets = MemorySecretStore();
    final share = PushShare(secrets);
    await share.write(seed: 'seed', hubIds: ['hub'], l: AppLocalizationsEn());
    await share.write(seed: '', hubIds: [], l: AppLocalizationsEn());
    expect(secrets.values, isEmpty);
  });
}
