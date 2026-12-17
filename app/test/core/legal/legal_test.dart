import 'dart:io';

import 'package:camstead/core/legal/legal.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/features/settings/presentation/screens/about_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

void main() {
  test('the copyright holder is Lightning Studio LLC', () {
    expect(legalEntity, 'Lightning Studio LLC');
    expect(copyrightNotice, '© 2026 Lightning Studio LLC');
  });

  test('every bundled license file ships with the app', () {
    final pubspec = File('pubspec.yaml').readAsStringSync();
    for (final path in [...bundledLicenseFiles.values, hubLicensesAsset]) {
      expect(File(path).existsSync(), isTrue, reason: path);
      expect(pubspec, contains(path), reason: '$path must be a declared asset');
    }
  });

  test('the hub inside the app names its picture decoder (ADR 0106)', () {
    expect(bundledLicenseFiles.keys, containsAll(['OpenH264', 'jpeg-encoder']));
    final openh264 = File(bundledLicenseFiles['OpenH264']!).readAsStringSync();
    expect(openh264, contains('Copyright (c) 2013, Cisco Systems'));
    final jpeg = File(bundledLicenseFiles['jpeg-encoder']!).readAsStringSync();
    expect(jpeg, contains('Independent JPEG Group'));
  });

  test('hub-licenses.json covers Rust crates, C libraries and NOTICE', () {
    final entries = parseHubLicenses(File(hubLicensesAsset).readAsStringSync())
        .toList();
    final packages = {for (final e in entries) ...e.packages};
    expect(
      packages,
      containsAll([
        'Camstead notices',
        'libopus',
        'opusic-sys',
        'aws-lc-rs',
        'aws-lc-sys',
        'SQLite',
        'libsqlite3-sys',
        'ring',
        'str0m',
        'retina',
        'tokio',
        'webpki-roots',
      ]),
    );
    final notice = entries
        .firstWhere((e) => e.packages.contains('Camstead notices'))
        .paragraphs
        .map((p) => p.text)
        .join('\n');
    expect(notice, contains('reolink_aio'));
    expect(notice, contains('go2rtc'));
    expect(notice, contains('Lightning Studio LLC'));
  });

  test('no file names "Camstead authors" as a copyright holder', () {
    final hits = Directory('lib')
        .listSync(recursive: true)
        .whereType<File>()
        .where((f) => f.path.endsWith('.dart') || f.path.endsWith('.arb'))
        .where((f) => f.readAsStringSync().contains('Camstead authors'));
    expect(hits.map((f) => f.path), isEmpty);
  });

  group('About', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
    });
    tearDown(GetIt.I.reset);

    testWidgets('shows the copyright and MPL-2.0; the licenses page '
        'carries the copyright too', (tester) async {
      await tester.pumpWidget(themedApp(const AboutScreen()));
      await tester.pumpAndSettle();
      expect(find.text(copyrightNotice), findsOneWidget);
      expect(find.text('Open source · MPL-2.0'), findsOneWidget);
      expect(find.byKey(const Key('about.source')), findsOneWidget);
      expect(SiteLinks.source.host, 'github.com');
      await tester.tap(find.byKey(const Key('about.licenses')));
      await tester.pumpAndSettle();
      expect(find.byType(LicensePage), findsOneWidget);
      expect(find.text(copyrightNotice), findsOneWidget);
    });
  });
}
