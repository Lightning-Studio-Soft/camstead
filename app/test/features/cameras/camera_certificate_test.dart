import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

/// An RTSPS camera with a new TLS certificate (ADR 0055): its picture says
/// so, live view's error reads as one line, and only the owner is asked to
/// trust it.

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

const _offered =
    'cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd';

FakeHubRepository _changed({HubRole role = HubRole.owner}) =>
    fakeHub(role: role)..changeCertificate(DemoHub.doorId, offered: _offered);

void main() {
  group('the wire', () {
    test('certificateChanged comes and goes with the camera', () {
      final json = {
        'id': 'c',
        'name': 'Porch',
        'brand': 'rtsp',
        'host': '192.168.1.42',
        'status': 'offline',
        'capabilities': <String, dynamic>{},
        'certificateChanged': {'pinned': 'ab' * 32, 'offered': _offered},
      };
      final c = Camera.fromJson(json);
      expect(c.certificateChanged?.offered, _offered);
      expect(c.toJson()['certificateChanged'], {
        'pinned': 'ab' * 32,
        'offered': _offered,
      });
      final back = c.copyWith(certificateAccepted: true);
      expect(back.certificateChanged, isNull);
      expect(back.toJson().containsKey('certificateChanged'), isFalse);
      expect(c.copyWith(name: 'x').certificateChanged, c.certificateChanged);
    });

    test('the hub error is one line', () {
      final l = AppLocalizationsEn();
      expect(
        failureText(
          l,
          const AppFailure(FailureKind.unknown, code: 'certificate_changed'),
        ),
        'Certificate changed',
      );
    });
  });

  group('CamerasCubit', () {
    test('only the owner is asked', () async {
      for (final (role, asked) in [
        (HubRole.owner, 1),
        (HubRole.admin, 0),
        (HubRole.member, 0),
        (HubRole.viewer, 0),
      ]) {
        final c = CamerasCubit(
          hub: _changed(role: role),
          cache: MemoryCameraCache(),
          clock: testClock,
        );
        await c.refresh();
        expect(c.certificatesChanged, hasLength(asked), reason: '$role');
        await c.close();
      }
    });

    test('accepting sends back the certificate offered', () async {
      final hub = _changed();
      final c = CamerasCubit(
        hub: hub,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      await c.refresh();
      final door = c.certificatesChanged.single;
      final result = await c.acceptCertificate(door);
      expect(result.isOk, isTrue);
      expect(c.certificatesChanged, isEmpty);
      final now = c.state.cameras.firstWhere((x) => x.id == DemoHub.doorId);
      expect(now.certificateChanged, isNull);
      // It changed again meanwhile: the hub says so.
      hub.changeCertificate(DemoHub.doorId, offered: 'ef' * 32);
      final stale = door.copyWith(
        certificateChanged: const CertificateChange(
          pinned: 'x',
          offered: _offered,
        ),
      );
      final again = await c.acceptCertificate(stale);
      expect(switch (again) {
        Err(:final failure) => failure.code,
        Ok() => null,
      }, 'certificate_changed');
      await c.close();
    });
  });

  group('the cameras', () {
    late ThemeCubit theme;
    setUpAll(() async {
      SharedPreferences.setMockInitialValues({});
      final prefs = await LocalPrefs.open();
      await registerScreenDeps(prefs: prefs);
      theme = await themeCubit(prefs);
    });
    tearDownAll(GetIt.I.reset);

    Future<CamerasCubit> show(
      WidgetTester tester,
      FakeHubRepository hub,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final cubit = CamerasCubit(
        hub: hub,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      addTearDown(cubit.close);
      await tester.pumpWidget(
        themedApp(
          const CamerasView(),
          providers: [
            BlocProvider<ThemeCubit>.value(value: theme),
            BlocProvider<CamerasCubit>.value(value: cubit),
          ],
        ),
      );
      await cubit.refresh();
      await frames(tester);
      return cubit;
    }

    testWidgets('the owner trusts the new certificate', (tester) async {
      await show(tester, _changed());
      final banner = find.byKey(const Key('cameras.certificateChanged'));
      expect(banner, findsOneWidget);
      expect(find.text('Certificate changed'), findsWidgets);

      await tester.tap(banner);
      await frames(tester);
      expect(find.text('Camera changed. Trust it?'), findsOneWidget);
      expect(
        find.textContaining('only if you reset or replaced it'),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('certificate.trust')));
      await frames(tester, 8);
      expect(find.text('Certificate trusted'), findsOneWidget);
      await frames(tester, 40);
      expect(banner, findsNothing);
      expect(find.text('Certificate changed'), findsNothing);
    });

    testWidgets('not now leaves it waiting', (tester) async {
      await show(tester, _changed());
      await tester.tap(find.byKey(const Key('cameras.certificateChanged')));
      await frames(tester);
      await tester.tap(find.text('Cancel'));
      await frames(tester, 12);
      expect(
        find.byKey(const Key('cameras.certificateChanged')),
        findsOneWidget,
      );
    });

    testWidgets('others see the picture say so, no banner', (tester) async {
      await show(tester, _changed(role: HubRole.member));
      expect(find.byKey(const Key('cameras.certificateChanged')), findsNothing);
      expect(find.text('Certificate changed'), findsWidgets);
    });
  });
}
