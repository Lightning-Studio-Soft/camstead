import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/tuya_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/verkada_sign_in.dart';
import 'package:camstead/features/local_ai/presentation/widgets/local_ai_name.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/home_away_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/home_away_screen.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/sharing/presentation/widgets/invite_link_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fake_phone_hub.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';
import 'pairing/pair_flow_fake.dart';

class _SeededPairing extends PairingCubit {
  _SeededPairing() : super(FakePairFlow());
}

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(HubSettingsState s) : super(fakeHub()) {
    emit(s);
  }
}

class _SeededUseAsHub extends UseAsHubCubit {
  _SeededUseAsHub(UseAsHubState s)
    : super(
        phone: GetIt.I<PhoneHub>(),
        keepAlive: const NoHubKeepAlive(),
        hub: fakeHub(),
      ) {
    emit(s);
  }
}

class _SeededAlerts extends AlertsCubit {
  _SeededAlerts(AlertsState s)
    : super(
        fakeHub(),
        timeZone: const LocalTimeZone('Europe/Paris'),
        clock: testClock,
      ) {
    emit(s);
  }
}

class _SeededHomeAway extends HomeAwayCubit {
  _SeededHomeAway(HomeAwayState s)
    : super(
        fakeHub(),
        reporter: GetIt.I<PresenceReporter>(),
        timeZone: () async => 'Europe/Lisbon',
      ) {
    emit(s);
  }
}

/// ADR 0109: the app runs on computers, so what they show says "device"
/// or nothing, never "phone". Phone only, Use as hub and the phones'
/// own features keep their words, and aren't on a computer.
void main() {
  late ThemeCubit themes;

  /// Every line on screen that says "phone".
  Set<String> phoneLines(WidgetTester tester) =>
      {
            for (final t in tester.widgetList<RichText>(
              find.byType(RichText, skipOffstage: false),
            ))
              t.text.toPlainText(),
          }
          .where(
            (t) => RegExp(r'\bphones?\b', caseSensitive: false).hasMatch(t),
          )
          .toSet();

  for (final os in [AppOs.macos, AppOs.windows, AppOs.linux]) {
    group(os.name, () {
      late VoidCallback reset;
      setUp(() async {
        reset = PlatformCaps.debugOverride(PlatformCaps(os, native: false));
        SharedPreferences.setMockInitialValues({});
        final prefs = await LocalPrefs.open();
        await registerScreenDeps(prefs: prefs);
        // A Mac scans (mobile_scanner): a stand-in for its camera.
        GetIt.I.registerSingleton<ScannerBuilder>(
          (context, onCode) => const SizedBox.expand(),
        );
        themes = await themeCubit(prefs);
      });
      tearDown(() async {
        reset();
        await GetIt.I.reset();
      });

      Future<void> show(WidgetTester tester, Widget child) async {
        tester.view
          ..physicalSize = const Size(2560, 6000)
          ..devicePixelRatio = 2;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(themedApp(child));
        await tester.pump();
        await tester.pump(const Duration(seconds: 1));
      }

      testWidgets('Welcome', (tester) async {
        await show(tester, const WelcomeScreen());
        expect(phoneLines(tester), isEmpty);
      });

      testWidgets('Pair', (tester) async {
        await show(
          tester,
          BlocProvider<PairingCubit>(
            create: (_) => _SeededPairing(),
            child: const PairView(),
          ),
        );
        // Windows and Linux paste the link; a Mac scans as a phone does.
        expect(
          find.byKey(const Key('pair.linkCard')),
          os == AppOs.macos ? findsNothing : findsOneWidget,
        );
        expect(phoneLines(tester), isEmpty);
      });

      testWidgets('Settings', (tester) async {
        await show(
          tester,
          BlocProvider<ThemeCubit>.value(
            value: themes,
            child: const SettingsScreen(),
          ),
        );
        // A window opens a page beside the list, not "Pick a setting".
        expect(
          find.byKey(const Key('pane.settings./settings/appearance')),
          findsOneWidget,
        );
        expect(phoneLines(tester), isEmpty);
      });

      testWidgets('Settings → Hub, its people', (tester) async {
        await show(
          tester,
          MultiBlocProvider(
            providers: [
              BlocProvider<HubSettingsCubit>(
                create: (_) => _SeededHubSettings(
                  HubSettingsState(
                    loading: false,
                    hub: DemoHub.hub(testNow, cameraCount: 4),
                    devices: DemoHub.devices(testNow),
                  ),
                ),
              ),
              BlocProvider<UseAsHubCubit>(
                create: (_) => UseAsHubCubit(
                  phone: GetIt.I<PhoneHub>(),
                  keepAlive: const NoHubKeepAlive(),
                  hub: fakeHub(),
                ),
              ),
              BlocProvider<CloudAlertsCubit>(
                create: (_) => CloudAlertsCubit(fakeHub()),
              ),
            ],
            child: const HubSettingsView(),
          ),
        );
        expect(find.textContaining('This device'), findsOneWidget);
        expect(phoneLines(tester), isEmpty);
      });

      // The desktop hub (ADR 0109): This computer on Welcome; Settings →
      // Hub as the home's hub, where only Pair a phone says "phone" (its
      // QR is for a phone's camera).
      group('as the hub', () {
        setUp(() async {
          final phone = FakePhoneHub(home: true)..hubId = 'phone-hub';
          await GetIt.I.unregister<PhoneHub>();
          GetIt.I.registerSingleton<PhoneHub>(phone);
          await GetIt.I<HubSessions>().addPaired(
            PairedHub(
              id: 'phone-hub',
              name: 'Home',
              addresses: const [],
              fingerprint: fakeB64,
              publicKey: fakeB64,
              deviceId: 'd1',
              role: HubRole.owner,
              pairedAt: testNow,
            ),
            'token',
          );
        });

        testWidgets('Welcome: Get started runs this computer', (tester) async {
          await show(
            tester,
            BlocProvider(
              create: (_) => PhoneSetupCubit(
                phoneHub: GetIt.I<PhoneHub>(),
                sessions: GetIt.I<HubSessions>(),
                pair: (_) async => throw UnimplementedError(),
                home: true,
              ),
              child: const WelcomeView(),
            ),
          );
          expect(find.text('Get started'), findsOneWidget);
          expect(
            find.text('No hub? This computer runs your cameras.'),
            findsOneWidget,
          );
          expect(phoneLines(tester), isEmpty);
        });

        testWidgets('Settings → Hub', (tester) async {
          await show(
            tester,
            MultiBlocProvider(
              providers: [
                BlocProvider<HubSettingsCubit>(
                  create: (_) => _SeededHubSettings(
                    HubSettingsState(
                      loading: false,
                      hub: DemoHub.hub(testNow, cameraCount: 4),
                      devices: DemoHub.devices(testNow),
                    ),
                  ),
                ),
                BlocProvider<UseAsHubCubit>(
                  create: (_) => _SeededUseAsHub(
                    const UseAsHubState(
                      on: true,
                      loginItem: LoginItemState.on,
                      incoming: true,
                    ),
                  ),
                ),
                BlocProvider<CloudAlertsCubit>(
                  create: (_) => CloudAlertsCubit(fakeHub()),
                ),
              ],
              child: const HubSettingsView(),
            ),
          );
          expect(find.byKey(const Key('hub.openAtLogin')), findsOneWidget);
          expect(find.byKey(const Key('hub.battery')), findsNothing);
          expect(find.byKey(const Key('hub.firewall')), findsOneWidget);
          // The rules are Private-only (desktop_hub.cpp): it says so.
          expect(find.text('Only on a Private network'), findsOneWidget);
          // Keep awake off: the line says the computer can sleep, not that
          // it won't (2026-12-04; on, it says it won't: the golden).
          expect(find.text('This computer can sleep'), findsOneWidget);
          expect(find.text("This computer won't sleep"), findsNothing);
          expect(phoneLines(tester), {'Pair a phone'});
        });

        // The v1 final pass (Linux): Settings said "AI on this computer",
        // its page and the Detection sheet "AI on this hub". The home's hub
        // is the hub, as Settings → Hub says: one name.
        testWidgets('the local AI is AI on this hub', (tester) async {
          await show(
            tester,
            BlocProvider<ThemeCubit>.value(
              value: themes,
              child: const SettingsScreen(),
            ),
          );
          expect(find.text('AI on this hub'), findsOneWidget);
          expect(find.text('AI on this computer'), findsNothing);
          expect(
            localAiName(lookupAppLocalizations(const Locale('en'))),
            'AI on this hub',
          );
          expect(
            localAiNotice(lookupAppLocalizations(const Locale('en'))),
            contains('the hub'),
          );
        });
      });

      group('with Use as hub off (this computer only)', () {
        setUp(() async {
          final phone = FakePhoneHub(home: false)..hubId = 'phone-hub';
          await GetIt.I.unregister<PhoneHub>();
          GetIt.I.registerSingleton<PhoneHub>(phone);
          await GetIt.I<HubSessions>().addPaired(
            PairedHub(
              id: 'phone-hub',
              name: 'This computer',
              addresses: const [],
              fingerprint: fakeB64,
              publicKey: fakeB64,
              deviceId: 'd1',
              role: HubRole.owner,
              pairedAt: testNow,
            ),
            'token',
          );
        });

        testWidgets('Settings and NeedsHub say computer, never phone', (
          tester,
        ) async {
          await show(
            tester,
            BlocProvider<ThemeCubit>.value(
              value: themes,
              child: const SettingsScreen(),
            ),
          );
          expect(find.text('This computer'), findsOneWidget);
          expect(phoneLines(tester), isEmpty);

          await show(
            tester,
            Scaffold(
              body: NeedsHubBody(
                feature: HubOnly.homeAway,
                canBeHome: true,
                onGo: (_) {},
              ),
            ),
          );
          expect(find.text('This computer'), findsOneWidget);
          expect(find.text('Another computer'), findsOneWidget);
          expect(phoneLines(tester), isEmpty);
        });

        testWidgets('the local AI is AI on this computer', (tester) async {
          await show(
            tester,
            BlocProvider<ThemeCubit>.value(
              value: themes,
              child: const SettingsScreen(),
            ),
          );
          expect(find.text('AI on this computer'), findsOneWidget);
          expect(find.text('AI on this hub'), findsNothing);
          expect(
            localAiName(lookupAppLocalizations(const Locale('en'))),
            'AI on this computer',
          );
          expect(
            localAiNotice(lookupAppLocalizations(const Locale('en'))),
            contains('this computer'),
          );
        });

        testWidgets('Camera settings and error/helper strings say computer', (
          tester,
        ) async {
          await registerCloudEnv();
          await show(
            tester,
            BlocProvider<CameraSettingsCubit>(
              create: (_) => SeededCameraSettings(fullCamera),
              child: const CameraSettingsView(),
            ),
          );
          expect(find.text('Record to this computer'), findsOneWidget);
          expect(phoneLines(tester), isEmpty);

          final ctx = tester.element(find.byType(CameraSettingsView));
          final l = ctx.l10n;
          for (final text in [
            failureText(
              l,
              const AppFailure(FailureKind.unknown, code: 'disk_full'),
            ),
            adminFailureText(
              l,
              const AppFailure(FailureKind.unknown, code: 'hub_login'),
            ),
            adminFailureText(
              l,
              const AppFailure(FailureKind.unknown, code: 'not_hub_network'),
            ),
            adminFailureText(
              l,
              const AppFailure(FailureKind.unknown, code: 'follows_hub'),
            ),
            cloudPasswordHelper(l, 'arlo')!,
            tuyaSecretHelper(l),
            verkadaKeyHelper(l),
          ]) {
            expect(text.toLowerCase(), contains('this computer'));
            expect(
              RegExp(r'\bphones?\b', caseSensitive: false).hasMatch(text),
              isFalse,
              reason: text,
            );
          }
        });
      });

      testWidgets('Notifications: no alert pictures', (tester) async {
        await show(
          tester,
          BlocProvider<AlertsCubit>(
            create: (_) => _SeededAlerts(
              AlertsState(
                now: testNow,
                loading: false,
                cameras: DemoHub.cameras(testNow),
              ),
            ),
            child: const AlertsView(),
          ),
        );
        expect(find.byKey(const Key('alerts.pictures')), findsNothing);
        expect(find.byKey(const Key('alerts.quiet')), findsOneWidget);
        expect(phoneLines(tester), isEmpty);
      });

      testWidgets('Home & Away: the household, no presence of its own', (
        tester,
      ) async {
        await show(
          tester,
          BlocProvider<HomeAwayCubit>(
            create: (_) => _SeededHomeAway(
              HomeAwayState(
                loading: false,
                automation: DemoHub.automation,
                mode: ModeState(mode: HubMode.home, since: testNow),
                devices: DemoHub.devices(testNow),
                phoneTimeZone: 'Europe/Lisbon',
              ),
            ),
            child: const HomeAwayView(),
          ),
        );
        expect(find.byKey(const Key('homeAway.share')), findsNothing);
        expect(find.byKey(const Key('homeAway.location')), findsNothing);
        expect(find.byKey(const Key('homeAway.household')), findsOneWidget);
        expect(phoneLines(tester), isEmpty);
      });

      testWidgets('Camera settings', (tester) async {
        await registerCloudEnv();
        await show(
          tester,
          BlocProvider<CameraSettingsCubit>(
            create: (_) => SeededCameraSettings(fullCamera),
            child: const CameraSettingsView(),
          ),
        );
        expect(phoneLines(tester), isEmpty);
      });

      testWidgets('An invite: Copy link, not Share', (tester) async {
        await show(
          tester,
          Scaffold(
            body: SingleChildScrollView(
              child: InviteLinkView(
                invite: PairingCode(
                  uri: 'camstead://pair?v=1&c=abc',
                  expiresAt: testNow.add(const Duration(hours: 1)),
                ),
              ),
            ),
          ),
        );
        expect(find.byKey(const Key('invite.copy')), findsOneWidget);
        expect(find.byKey(const Key('invite.share')), findsNothing);
        expect(phoneLines(tester), isEmpty);
      });
    });
  }
}
