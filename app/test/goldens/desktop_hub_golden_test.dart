import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/pair_phone_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/pair_phone_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_phone_hub.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(super._hub, HubSettingsState s) {
    emit(s);
  }
}

/// The hub inside the app as a real hub (the fake is the demo hub).
class _ComputerHubRepo extends FakeHubRepository {
  _ComputerHubRepo() : super(clock: testClock);
  @override
  bool get isDemo => false;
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

class _SeededPairPhone extends PairPhoneCubit {
  _SeededPairPhone(PairPhoneState s)
    : super(phone: GetIt.I<PhoneHub>(), hub: fakeHub(), clock: testClock) {
    emit(s);
  }
}

/// The desktop app as the hub (ADR 0109): Welcome's This computer, the
/// hub's status in Settings → Hub (tray, login item, keep awake, the
/// firewall on Windows), and Pair a phone's QR.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    final phone = FakePhoneHub(home: true)..hubId = 'phone-hub';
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
  });
  tearDownAll(GetIt.I.reset);

  desktopGolden(
    'welcome this computer',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      BlocProvider(
        create: (_) => PhoneSetupCubit(
          phoneHub: GetIt.I<PhoneHub>(),
          sessions: GetIt.I<HubSessions>(),
          pair: (_) async => throw UnimplementedError(),
          home: true,
        ),
        child: const WelcomeView(),
      ),
    ),
  );

  Widget hubSettings(WideScenario w, UseAsHubState asHub) => wide(
    spec: w.spec,
    scale: w.scale,
    size: w.size,
    providers: [
      BlocProvider<HubSettingsCubit>(
        create: (_) => _SeededHubSettings(
          _ComputerHubRepo(),
          HubSettingsState(
            loading: false,
            hub: DemoHub.hub(testNow, cameraCount: 2),
            devices: DemoHub.devices(testNow).take(2).toList(),
            cloud: const CloudSettings(
              mode: CloudMode.camstead,
              chosen: true,
              locked: false,
              status: CloudStatus.online,
            ),
          ),
        ),
      ),
      BlocProvider<CloudAlertsCubit>(
        create: (_) => CloudAlertsCubit(fakeHub()),
      ),
      BlocProvider<UseAsHubCubit>(create: (_) => _SeededUseAsHub(asHub)),
    ],
    const HubSettingsView(),
  );

  desktopGolden(
    'hub settings this computer',
    os: AppOs.windows,
    (w) => hubSettings(
      w,
      const UseAsHubState(
        on: true,
        lan: ['192.168.1.20:8443'],
        loginItem: LoginItemState.on,
        keepAwake: true,
        incoming: false,
      ),
    ),
  );

  // GNOME without the AppIndicator extension, the Mac's login item
  // waiting for approval.
  desktopGolden(
    'hub settings no tray',
    (w) => hubSettings(
      w,
      const UseAsHubState(
        on: true,
        lan: ['192.168.1.20:8443'],
        loginItem: LoginItemState.needsApproval,
        tray: false,
      ),
    ),
  );

  desktopGolden(
    'pair a phone',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      BlocProvider<PairPhoneCubit>(
        create: (_) => _SeededPairPhone(
          PairPhoneState(
            loading: false,
            link: phoneLink,
            expiresAt: testNow.add(const Duration(minutes: 10)),
            requests: [
              PairRequestInfo(
                id: 'r1',
                deviceName: 'Pixel 9',
                platform: 'android',
                requestedAt: testNow,
                expiresAt: testNow.add(const Duration(minutes: 10)),
              ),
            ],
          ),
        ),
        child: const PairPhoneView(),
      ),
    ),
  );
}
