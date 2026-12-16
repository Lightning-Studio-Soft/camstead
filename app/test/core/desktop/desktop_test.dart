import 'dart:async';
import 'dart:io';

import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/design/cs_pressable.dart';
import 'package:camstead/core/desktop/desktop_window.dart';
import 'package:camstead/core/desktop/keyring.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/links/incoming_links.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/widgets/device_icon.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:local_auth/local_auth.dart';

import '../../helpers/themed.dart';

class _BrokenSecrets implements SecretStore {
  bool broken = true;
  final values = <String, String>{};

  void _check() {
    if (broken) throw PlatformException(code: 'no_secret_service');
  }

  @override
  Future<String?> read(String key) async {
    _check();
    return values[key];
  }

  @override
  Future<void> write(String key, String value) async {
    _check();
    values[key] = value;
  }

  @override
  Future<void> delete(String key) async {
    _check();
    values.remove(key);
  }

  @override
  Future<void> deleteAll() async => values.clear();
}

/// ADR 0109: the pieces a computer adds.
void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('camstead:// links', () {
    test('a pairing link opens the pair screen with it', () {
      const link =
          'camstead://pair?v=1&h=h1&n=Home&a=192.168.1.20:8443&fp=fp&c=cc';
      final route = IncomingLinks.routeFor(Uri.parse(link))!;
      expect(route, AppRoutes.pairWith(link));
      expect(Uri.parse(route).queryParameters['link'], link);
    });

    test('anything else is ignored', () {
      expect(IncomingLinks.routeFor(Uri.parse('camstead://other')), isNull);
      expect(
        IncomingLinks.routeFor(Uri.parse('https://x.example/pair')),
        isNull,
      );
    });

    test('each link that arrives is opened', () async {
      final links = StreamController<Uri>();
      final opened = <String>[];
      final incoming = IncomingLinks(links: links.stream, open: opened.add)
        ..start();
      links
        ..add(Uri.parse('camstead://pair?v=1&c=1'))
        ..add(Uri.parse('camstead://nothing'));
      await Future<void>.delayed(Duration.zero);
      expect(opened, hasLength(1));
      await incoming.dispose();
      await links.close();
    });
  });

  group('the window place', () {
    test('kept and read back, maximised too', () {
      const place = WindowPlace(
        Rect.fromLTWH(40, 30, 1300, 820),
        maximized: true,
      );
      expect(place.format(), '40,30,1300,820,max');
      final back = WindowPlace.parse(place.format())!;
      expect(back.bounds, place.bounds);
      expect(back.maximized, isTrue);
    });

    test('nothing usable: null (the first size, centred)', () {
      expect(WindowPlace.parse(null), isNull);
      expect(WindowPlace.parse('1,2,3'), isNull);
      expect(WindowPlace.parse('a,b,c,d'), isNull);
      // Smaller than the window may be.
      expect(WindowPlace.parse('0,0,300,500'), isNull);
    });
  });

  group('the keyring (Linux)', () {
    test('no Secret Service: not ok, then ok once it answers', () async {
      final secrets = _BrokenSecrets();
      final status = KeyringStatus(secrets: secrets, needed: true);
      await status.check();
      expect(status.ok, isFalse);
      secrets.broken = false;
      var back = 0;
      await status.check(onBack: () async => back++);
      expect(status.ok, isTrue);
      expect(back, 1);
      expect(secrets.values, isEmpty, reason: 'the check leaves nothing');
    });

    test('elsewhere it never asks', () async {
      final status = KeyringStatus(secrets: _BrokenSecrets(), needed: false);
      await status.check();
      expect(status.ok, isTrue);
    });
  });

  group('Save as and Copy (no share sheet)', () {
    late Directory dir;
    setUp(() => dir = Directory.systemTemp.createTempSync('cs-save'));
    tearDown(() => dir.deleteSync(recursive: true));

    test('a clip is copied where the person picked', () async {
      final from = File('${dir.path}/clip.mp4')..writeAsBytesSync([1, 2, 3]);
      String? asked;
      final saver = FileGallerySaver(
        pickPath: (name, label, ext) async {
          asked = '$name $label $ext';
          return '${dir.path}/picked.mp4';
        },
      );
      expect(
        await saver.saveVideo(ClipFile(from.path), name: 'camstead-1.mp4'),
        SaveOutcome.saved,
      );
      expect(asked, 'camstead-1.mp4 MP4 mp4');
      expect(File('${dir.path}/picked.mp4').readAsBytesSync(), [1, 2, 3]);
    });

    test('closing the dialog saves nothing and says nothing', () async {
      final saver = FileGallerySaver(pickPath: (_, _, _) async => null);
      expect(
        await saver.saveImage(Uint8List.fromList([9]), name: 'snap'),
        SaveOutcome.cancelled,
      );
    });

    test('a snapshot gets its .jpg', () async {
      String? named;
      final saver = FileGallerySaver(
        pickPath: (name, _, _) async {
          named = name;
          return '${dir.path}/$name';
        },
      );
      await saver.saveImage(Uint8List.fromList([9]), name: 'snap');
      expect(named, 'snap.jpg');
    });

    test('a link is copied, a key file saved', () async {
      final copied = <String>[];
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, (call) async {
            if (call.method == 'Clipboard.setData') {
              copied.add((call.arguments as Map)['text'] as String);
            }
            return null;
          });
      addTearDown(
        () => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
            .setMockMethodCallHandler(SystemChannels.platform, null),
      );
      final sharer = DesktopSharer(
        pickPath: (name) async => '${dir.path}/$name',
      );
      await sharer.shareText('camstead://pair?v=1');
      expect(copied, ['camstead://pair?v=1']);
      await sharer.shareTextFile('keys', name: 'camstead-keys.txt');
      expect(File('${dir.path}/camstead-keys.txt').readAsStringSync(), 'keys');
    });
  });

  test('a Mac unlocks with Touch ID, Windows with Windows Hello', () {
    expect(
      LocalAuthBiometrics.kindOf([
        BiometricType.fingerprint,
      ], TargetPlatform.macOS),
      BiometricKind.touchId,
    );
    expect(
      LocalAuthBiometrics.kindOf([
        BiometricType.weak,
        BiometricType.strong,
      ], TargetPlatform.windows),
      BiometricKind.windowsHello,
    );
    expect(
      LocalAuthBiometrics.kindOf(const [], TargetPlatform.windows),
      isNull,
    );
  });

  testWidgets('a right-click opens what a long press opens', (tester) async {
    var menus = 0;
    await tester.pumpWidget(
      themedApp(
        Center(
          child: CsPressable(
            onTap: () {},
            onLongPress: () => menus++,
            child: const SizedBox.square(dimension: 80),
          ),
        ),
      ),
    );
    await tester.tap(find.byType(CsPressable), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    expect(menus, 1);
  });

  test('People: a computer has its own icon', () {
    expect(deviceIcon('desktop'), CsIconsFill.desktop);
    expect(deviceIcon('ios'), CsIconsFill.appleLogo);
    expect(deviceIcon('android'), CsIconsFill.androidLogo);
    expect(deviceIcon('web'), CsIconsFill.globe);
  });
}
