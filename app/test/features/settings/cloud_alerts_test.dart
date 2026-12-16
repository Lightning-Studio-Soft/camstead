import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';
import 'settings_screens_test.dart' show frames;
import 'use_as_hub_test.dart' show FakeKeepAlive;

/// The hub inside the app, answering for alerts through the cloud as told.
class AlertsHub extends FakeHubRepository {
  AlertsHub(this.states) : super(clock: testClock, bundle: DiskBundle());

  /// What each camera says once alerts are on.
  List<CloudAlertState> states;
  bool enabled = false;
  AppFailure? refuse;

  @override
  bool get isDemo => false;

  CloudAlerts get _now => CloudAlerts(
    enabled: enabled,
    cameras: [
      if (enabled)
        for (final (i, s) in states.indexed)
          CloudAlertCamera(cameraId: 'c$i', state: s),
    ],
  );

  @override
  Future<Result<CloudAlerts>> cloudAlerts() async => Ok(_now);

  @override
  Future<Result<CloudAlerts>> setCloudAlerts({required bool enabled}) async {
    if (refuse case final f?) return Err(f);
    this.enabled = enabled;
    return Ok(_now);
  }
}

CloudAlertsState on(List<CloudAlertState> states) => CloudAlertsState(
  alerts: CloudAlerts(
    enabled: true,
    cameras: [
      for (final (i, s) in states.indexed)
        CloudAlertCamera(cameraId: 'c$i', state: s),
    ],
  ),
);

void main() {
  test('one line for every camera: a problem first, then at home', () {
    const s = CloudAlertState.values;
    expect(const CloudAlertsState().summary, CloudAlertsSummary.off);
    expect(on([s[0]]).summary, CloudAlertsSummary.armed);
    expect(
      on([CloudAlertState.armed, CloudAlertState.home]).summary,
      CloudAlertsSummary.home,
    );
    expect(
      on([CloudAlertState.home, CloudAlertState.failed]).summary,
      CloudAlertsSummary.failed,
    );
    expect(
      on([CloudAlertState.failed, CloudAlertState.noPhone]).summary,
      CloudAlertsSummary.noPhone,
    );
    expect(
      on([CloudAlertState.unsupported]).summary,
      CloudAlertsSummary.unsupported,
    );
    expect(on([]).summary, CloudAlertsSummary.unsupported);
    expect(
      on([CloudAlertState.unsupported, CloudAlertState.armed]).summary,
      CloudAlertsSummary.armed,
      reason: 'the cameras that can send them do',
    );
  });

  blocTest<CloudAlertsCubit, CloudAlertsState>(
    'switching on sets every camera up, and says so',
    build: () => CloudAlertsCubit(AlertsHub([CloudAlertState.home])),
    act: (c) => c.setEnabled(enabled: true),
    expect: () => [
      const CloudAlertsState(busy: true),
      on([CloudAlertState.home]).copyWith(effect: CloudAlertsEffect.on),
    ],
  );

  blocTest<CloudAlertsCubit, CloudAlertsState>(
    'a hub that refuses keeps it off and says why',
    build: () => CloudAlertsCubit(
      AlertsHub([])..refuse = const AppFailure(FailureKind.offline),
    ),
    act: (c) => c.setEnabled(enabled: true),
    expect: () => [
      const CloudAlertsState(busy: true),
      const CloudAlertsState(
        failure: AppFailure(FailureKind.offline),
        effect: CloudAlertsEffect.failed,
        effectId: 1,
      ),
    ],
  );

  testWidgets('Settings → Hub on this phone: Away alerts, then at home', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    addTearDown(GetIt.I.reset);
    final themes = await themeCubit(prefs);
    addTearDown(themes.close);
    final phone = FakePhoneHub()..hubId = 'phone-hub';
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(phone);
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
    tester.view
      ..physicalSize = const Size(1170, 4000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final hub = AlertsHub([CloudAlertState.home]);
    await tester.pumpWidget(
      themedApp(
        MultiBlocProvider(
          providers: [
            BlocProvider(
              create: (_) {
                final c = HubSettingsCubit(hub);
                unawaited(c.load());
                return c;
              },
            ),
            BlocProvider(
              create: (_) => UseAsHubCubit(
                phone: phone,
                keepAlive: FakeKeepAlive(),
                hub: hub,
              ),
            ),
            BlocProvider(
              create: (_) {
                final c = CloudAlertsCubit(hub);
                unawaited(c.load());
                return c;
              },
            ),
          ],
          child: const HubSettingsView(),
        ),
        providers: [BlocProvider<ThemeCubit>.value(value: themes)],
      ),
    );
    await frames(tester);
    CsRow row() =>
        tester.widget<CsRow>(find.byKey(const Key('hub.awayAlerts')));
    expect(row().value, 'Off');

    await tester.tap(find.byKey(const Key('hub.awayAlerts')));
    await frames(tester);
    expect(find.text('Send away alerts?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('hub.confirmAwayAlerts')));
    await frames(tester);
    expect(find.text('Away alerts are on'), findsOneWidget);
    expect(row().value, 'On');
    expect(row().subtitle, 'Paused at home');

    // Off at once, without asking.
    await tester.tap(find.byKey(const Key('hub.awayAlerts')));
    await frames(tester);
    expect(row().value, 'Off');
    expect(hub.enabled, isFalse);
  });
}
