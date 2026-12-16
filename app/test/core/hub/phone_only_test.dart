import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_sheets.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

PairedHub _hub(String id) => PairedHub(
  id: id,
  name: 'Home',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

void main() {
  late FakePhoneHub phone;
  late LocalPrefs prefs;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    phone = FakePhoneHub()..hubId = 'phone-hub';
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(phone);
  });
  tearDown(GetIt.I.reset);

  test('Phone only: the hub inside the app, not the home hub', () async {
    await GetIt.I<HubSessions>().addPaired(_hub('phone-hub'), 'token');
    expect(phoneOnlyActive(), isTrue);
    phone.home = true;
    expect(phoneOnlyActive(), isFalse, reason: 'Use as hub: a real hub');
    phone.home = false;
    await GetIt.I<HubSessions>().addPaired(_hub('home-hub'), 'token');
    await GetIt.I<HubSessions>().switchTo('home-hub');
    expect(phoneOnlyActive(), isFalse, reason: 'another hub is showing');
  });

  test('errors say this phone, not the hub', () async {
    await GetIt.I<HubSessions>().addPaired(_hub('phone-hub'), 'token');
    final l = AppLocalizationsEn();
    expect(
      failureText(l, const AppFailure(FailureKind.offline)),
      l.errorOfflinePhone,
    );
    expect(
      failureText(l, const AppFailure(FailureKind.server, code: 'disk_full')),
      l.errorDiskFullPhone,
    );
  });

  testWidgets('Settings: hub-only rows show, marked, and say why', (
    tester,
  ) async {
    await GetIt.I<HubSessions>().addPaired(_hub('phone-hub'), 'token');
    final themes = await themeCubit(prefs);
    addTearDown(themes.close);
    tester.view
      ..physicalSize = const Size(1170, 4000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      themedApp(
        const SettingsScreen(),
        providers: [BlocProvider<ThemeCubit>.value(value: themes)],
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Phone only'), findsOneWidget);
    expect(find.text('This phone'), findsOneWidget);
    expect(find.text('Needs a hub at home'), findsWidgets);
    await tester.tap(find.byKey(const Key('settings.homeAway')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('needsHub.why')), findsOneWidget);
    expect(find.byKey(const Key('needsHub.pair')), findsOneWidget);
  });

  testWidgets("a camera's groups: no sharing hint in Phone only", (
    tester,
  ) async {
    const camera = Camera(
      id: 'c1',
      name: 'Porch',
      brand: 'reolink',
      host: '10.0.0.2',
      status: CameraStatus.online,
      capabilities: CameraCapabilities(),
    );
    Future<Widget> picker() async => themedApp(
      CameraGroupPicker(
        camera: camera,
        groups: const [],
        create: (_) async => const Err(AppFailure(FailureKind.server)),
      ),
    );
    const hint = 'Cameras in a shared group are shared too';
    await GetIt.I<HubSessions>().addPaired(_hub('home-hub'), 'token');
    await tester.pumpWidget(await picker());
    expect(find.text(hint), findsOneWidget, reason: 'a hub shares groups');

    await GetIt.I<HubSessions>().addPaired(_hub('phone-hub'), 'token');
    await GetIt.I<HubSessions>().switchTo('phone-hub');
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(await picker());
    expect(find.text(hint), findsNothing, reason: 'nobody to share with');
  });
}
