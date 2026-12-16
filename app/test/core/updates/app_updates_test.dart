import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/updates/app_updates.dart';
import 'package:clock/clock.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// "Update available" on a computer (ADR 0109, packaging): release.json
/// (contracts/updates.md) read at most once a day, silently.
void main() {
  final fixture = File('../contracts/fixtures/updates/release.json')
      .readAsStringSync();

  group('AppRelease', () {
    test('reads the fixture sums.sh wrote', () {
      final r = AppRelease.parse(fixture)!;
      expect(r.version, '0.2.0');
      expect(r.build, 31);
      expect(r.platforms, [
        'linux-x86_64',
        'macos-universal',
        'windows-x86_64',
      ]);
      for (final os in [AppOs.linux, AppOs.macos, AppOs.windows]) {
        expect(r.hasDownloadFor(os), isTrue, reason: os.name);
      }
      expect(r.hasDownloadFor(AppOs.android), isFalse);
    });

    test(
      'reads what sums.sh writes now',
      () async {
        final dir = await Directory.systemTemp.createTemp('sums');
        addTearDown(() => dir.delete(recursive: true));
        File('${dir.path}/camstead-1.0.0-linux-x86_64.AppImage')
            .writeAsStringSync('x');
        File('${dir.path}/camstead-1.0.0-windows-x86_64-setup.exe')
            .writeAsStringSync('y');
        File('${dir.path}/not-a-download.txt').writeAsStringSync('z');
        final run = await Process.run(
          'bash',
          ['release/sums.sh', dir.path],
          environment: {
            'VERSION': '1.0.0',
            'BUILD': '40',
            'COMMIT': 'c0ffee',
            'SOURCE_DATE_EPOCH': '1793000000',
          },
        );
        expect(run.exitCode, 0, reason: '${run.stderr}');
        final text = File('${dir.path}/release.json').readAsStringSync();
        final json = jsonDecode(text) as Map<String, Object?>;
        expect(json['name'], 'camstead');
        expect(json['commit'], 'c0ffee');
        final r = AppRelease.parse(text)!;
        expect(r.version, '1.0.0');
        expect(r.build, 40);
        expect(r.platforms, ['linux-x86_64', 'windows-x86_64']);
        expect(File('${dir.path}/SHA256SUMS').readAsLinesSync(), hasLength(2));
      },
      // GNU date, stat and find: the release machine's tools.
      skip: !Platform.isLinux,
    );

    test('ignores anything that is not a release', () {
      for (final text in [
        '',
        '<html>404</html>',
        '[]',
        '{"version": "0.2.0-beta", "build": 1, "files": []}',
        '{"version": "v1", "files": []}',
        '{"version": "0.2.0", "build": "31", "files": []}',
        '{"version": "0.2.0", "build": -1, "files": []}',
        '{"version": "0.2.0", "build": 1}',
        '{"build": 1, "files": []}',
      ]) {
        expect(AppRelease.parse(text), isNull, reason: text);
      }
      // No build is build 0; odd entries in files are skipped.
      final r = AppRelease.parse(
        '{"version": "1.2", "files": [{"platform": "macos-arm64"}, 3, {}]}',
      )!;
      expect(r.build, 0);
      expect(r.platforms, ['macos-arm64']);
    });

    test('newer: the version numbers, then the build', () {
      AppRelease r(String v, [int b = 0]) =>
          AppRelease(version: v, build: b, platforms: const []);
      expect(r('0.1.1').isNewerThan('0.1.0', 23), isTrue);
      expect(r('0.2.0').isNewerThan('0.1.9', 99), isTrue);
      expect(r('0.10.0').isNewerThan('0.9.0', 0), isTrue);
      expect(r('1.0').isNewerThan('0.99.99', 0), isTrue);
      expect(r('0.1.0', 24).isNewerThan('0.1.0', 23), isTrue);
      expect(r('0.1.0', 23).isNewerThan('0.1.0', 23), isFalse);
      expect(r('0.1', 23).isNewerThan('0.1.0', 23), isFalse);
      expect(r('0.1.0', 99).isNewerThan('0.1.1', 1), isFalse);
      expect(r('0.0.9').isNewerThan('0.1.0', 0), isFalse);
      // A running version it can't read is never older.
      expect(r('9.0.0').isNewerThan('dev', 0), isFalse);
    });
  });

  group('AppUpdates', () {
    late LocalPrefs prefs;
    final start = DateTime.utc(2026, 10, 27, 9);
    final url = Uri.parse('https://example.test/release.json');

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      prefs = await LocalPrefs.open();
    });

    String release(String version, {List<String>? platforms}) => jsonEncode({
      'name': 'camstead',
      'version': version,
      'build': 1,
      'files': [
        for (final p
            in platforms ??
                ['linux-x86_64', 'macos-universal', 'windows-x86_64'])
          {'platform': p},
      ],
    });

    AppUpdates updates(
      Clock clock,
      ReleaseFetch fetch, {
      AppOs os = AppOs.linux,
      Uri? at,
      bool noUrl = false,
    }) => AppUpdates(
      prefs: prefs,
      clock: clock,
      version: '0.1.0',
      build: 23,
      os: os,
      url: noUrl ? null : (at ?? url),
      fetch: fetch,
    );

    test(
      'a newer release shows once read, and is kept for the next start',
      () async {
        final asked = <Uri>[];
        final u = updates(Clock.fixed(start), (at) async {
          asked.add(at);
          return release('0.2.0');
        });
        addTearDown(u.dispose);
        var told = 0;
        u.addListener(() => told++);
        await u.check();
        expect(asked, [url]);
        expect(u.available?.version, '0.2.0');
        expect(told, 1);

        // The next start, the same day: the answer at once, no read.
        final next = updates(Clock.fixed(start.add(const Duration(hours: 5))), (
          _,
        ) {
          fail('read twice in a day');
        });
        addTearDown(next.dispose);
        next.start();
        expect(next.available?.version, '0.2.0');
      },
    );

    test('reads at most once a day', () {
      fakeAsync((async) {
        var now = start;
        var reads = 0;
        final u = updates(Clock(() => now), (_) async {
          reads++;
          return release('0.1.0');
        })..start();
        async.flushMicrotasks();
        expect(reads, 1);
        expect(u.available, isNull);
        // Each hour the app asks; only a day later does it read.
        for (var h = 1; h < 24; h++) {
          now = start.add(Duration(hours: h));
          async
            ..elapse(AppUpdates.tick)
            ..flushMicrotasks();
        }
        expect(reads, 1);
        now = start.add(const Duration(hours: 24));
        async
          ..elapse(AppUpdates.tick)
          ..flushMicrotasks();
        expect(reads, 2);
        // A clock set back reads again.
        now = start.subtract(const Duration(days: 3));
        async
          ..elapse(AppUpdates.tick)
          ..flushMicrotasks();
        expect(reads, 3);
        u.dispose();
      });
    });

    test('a failed read is silent and waits a day like a good one', () async {
      var reads = 0;
      final fails = <ReleaseFetch>[
        (_) async => throw const SocketException('offline'),
        (_) async => null, // a 404, a redirect, too big
        (_) async => '<html>not found</html>',
      ];
      for (final fetch in fails) {
        SharedPreferences.setMockInitialValues({});
        prefs = await LocalPrefs.open();
        final u = updates(Clock.fixed(start), (at) {
          reads++;
          return fetch(at);
        });
        addTearDown(u.dispose);
        var told = 0;
        u.addListener(() => told++);
        await u.check();
        await u.check();
        expect(u.available, isNull);
        expect(told, 0);
        expect(prefs.getString(LocalPrefs.kUpdateCheckedAt), isNotNull);
      }
      expect(reads, 3);
    });

    test('a read that never answers gives up', () {
      fakeAsync((async) {
        final u = updates(
          Clock.fixed(start),
          (_) => Completer<String?>().future,
        );
        var done = false;
        unawaited(u.check().then((_) => done = true));
        async.elapse(AppUpdates.timeout - const Duration(seconds: 1));
        expect(done, isFalse);
        async.elapse(const Duration(seconds: 2));
        expect(done, isTrue);
        expect(u.available, isNull);
        u.dispose();
      });
    });

    test('nothing for the same version, an older one, or another OS', () async {
      for (final (text, os) in [
        (release('0.1.0'), AppOs.linux),
        (release('0.0.9'), AppOs.windows),
        (release('0.2.0', platforms: ['windows-x86_64']), AppOs.macos),
      ]) {
        SharedPreferences.setMockInitialValues({});
        prefs = await LocalPrefs.open();
        final u = updates(Clock.fixed(start), (_) async => text, os: os);
        addTearDown(u.dispose);
        await u.check();
        expect(u.available, isNull, reason: '$text on ${os.name}');
      }
    });

    test('no URL (phones, tests, UPDATE_URL empty): no read at all', () async {
      final u = updates(
        Clock.fixed(start),
        (_) => fail('read without a URL'),
        noUrl: true,
      );
      addTearDown(u.dispose);
      u.start();
      await u.check();
      expect(u.available, isNull);
      expect(prefs.getString(LocalPrefs.kUpdateCheckedAt), isNull);
    });
  });

  group('fetchRelease', () {
    late HttpServer server;
    late Uri base;

    setUp(() async {
      server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      base = Uri.parse('http://127.0.0.1:${server.port}');
      server.listen((request) {
        final r = request.response;
        switch (request.uri.path) {
          case '/release.json':
            r.write(fixture);
          case '/moved':
            r
              ..statusCode = HttpStatus.movedPermanently
              ..headers.set('location', '$base/release.json');
          case '/big':
            r.write('x' * (300 * 1024));
          default:
            r.statusCode = HttpStatus.notFound;
        }
        unawaited(r.close());
      });
    });
    tearDown(() => server.close(force: true));

    test('a 200 answer is its text', () async {
      expect(await fetchRelease(base.resolve('/release.json')), fixture);
    });

    test('a 404, a redirect or a big answer is nothing', () async {
      expect(await fetchRelease(base.resolve('/missing')), isNull);
      expect(await fetchRelease(base.resolve('/moved')), isNull);
      expect(await fetchRelease(base.resolve('/big')), isNull);
    });
  });
}
