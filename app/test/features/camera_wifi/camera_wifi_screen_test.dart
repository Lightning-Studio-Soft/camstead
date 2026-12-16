import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_admin.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/screens/network_screen.dart';
import 'package:camstead/features/camera_wifi/presentation/cubit/camera_wifi_cubit.dart';
import 'package:camstead/features/camera_wifi/presentation/screens/camera_wifi_screen.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/camera_settings_fixtures.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _password = 'correct horse 1';

/// A camera on its cable, with no list of networks.
class _Wired extends FakeHubRepository {
  _Wired() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CameraWifi>> cameraWifi(String cameraId) async =>
      const Ok(CameraWifi(revision: 'r', ssid: '', link: WifiLink.lan));
}

/// The camera's own test says no.
class _TestFails extends FakeHubRepository {
  _TestFails() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CameraWifi>> changeCameraWifi(
    String cameraId,
    WifiChange change,
  ) async => const Err(
    AppFailure(FailureKind.unknown, code: 'wifi_test_failed', status: 409),
  );
}

void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  void tall(WidgetTester tester) {
    tester.view
      // Camera settings' Network row is under the camera's picture.
      ..physicalSize = const Size(1170, 4500)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  Future<CameraWifiCubit> pumpWifi(
    WidgetTester tester,
    FakeHubRepository hub,
  ) async {
    tall(tester);
    final cubit = CameraWifiCubit(hub, DemoHub.livingId, pollEvery: null);
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<CameraWifiCubit>.value(
          value: cubit,
          child: const CameraWifiView(),
        ),
      ),
    );
    await cubit.load();
    await tester.pumpAndSettle();
    return cubit;
  }

  Future<void> tapKey(WidgetTester tester, String key) async {
    await tester.ensureVisible(find.byKey(Key(key)));
    await tester.tap(find.byKey(Key(key)));
    await tester.pumpAndSettle();
  }

  testWidgets('the network, its signal, band and link', (tester) async {
    final semantics = tester.ensureSemantics();
    await pumpWifi(tester, fakeHub());
    expect(find.text('Home'), findsOneWidget);
    expect(find.text('Good · -61\u00a0dBm'), findsOneWidget);
    expect(find.bySemanticsLabel(RegExp('3 of 4 bars')), findsOneWidget);
    expect(find.text('2.4 GHz'), findsOneWidget);
    expect(find.text('Wi-Fi'), findsWidgets);
    expect(find.byKey(const Key('cameraWifi.change')), findsOneWidget);
    expect(find.byKey(const Key('cameraWifi.status')), findsNothing);
    semantics.dispose();
  });

  testWidgets('Change network: pick one, its password, confirm, and it joins', (
    tester,
  ) async {
    final hub = fakeHub();
    final cubit = await pumpWifi(tester, hub);
    await tapKey(tester, 'cameraWifi.change');
    // What the camera sees, strongest first, and the line about the hub.
    expect(find.byKey(const Key('cameraWifi.networks')), findsOneWidget);
    expect(find.text('Pick a network your hub is on'), findsOneWidget);
    expect(find.text('In use'), findsOneWidget);
    await tapKey(tester, 'cameraWifi.network.Home-5G');
    // Its name is the one picked; a short password is said under the field.
    expect(
      tester
          .widget<TextField>(find.byKey(const Key('cameraWifi.name')))
          .readOnly,
      isTrue,
    );
    await tester.enterText(
      find.byKey(const Key('cameraWifi.password')),
      'short',
    );
    await tapKey(tester, 'cameraWifi.join');
    expect(find.text('8 to 63 characters'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('cameraWifi.password')),
      _password,
    );
    await tapKey(tester, 'cameraWifi.join');
    // It goes offline for a moment: asked first.
    expect(find.text('Switch network?'), findsOneWidget);
    expect(find.text('The camera goes offline for a moment'), findsOneWidget);
    await tapKey(tester, 'cameraWifi.confirm');
    expect(find.text('Joining Home-5G'), findsOneWidget);
    expect(hub.wifiWrites, [(DemoHub.livingId, 'Home-5G')]);
    // While it's going, nothing else starts.
    expect(
      tester
          .widget<CsButton>(find.byKey(const Key('cameraWifi.change')))
          .onPressed,
      isNull,
    );
    // The hub found it there.
    await cubit.load();
    await tester.pumpAndSettle();
    expect(find.text('On Home-5G now'), findsOneWidget);
    expect(find.text('Found at 192.168.1.157'), findsOneWidget);
    expect(find.text('5 GHz'), findsOneWidget);
  });

  testWidgets('an open network goes straight to the confirmation', (
    tester,
  ) async {
    final hub = fakeHub();
    await pumpWifi(tester, hub);
    await tapKey(tester, 'cameraWifi.change');
    await tapKey(tester, 'cameraWifi.network.Cafe Guest');
    expect(find.byKey(const Key('cameraWifi.password')), findsNothing);
    // Cancel: nothing sent.
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(hub.wifiWrites, isEmpty);
    expect(find.byKey(const Key('cameraWifi.status')), findsNothing);
  });

  testWidgets('another network typed by name', (tester) async {
    final hub = fakeHub();
    await pumpWifi(tester, hub);
    await tapKey(tester, 'cameraWifi.change');
    await tapKey(tester, 'cameraWifi.other');
    await tester.enterText(find.byKey(const Key('cameraWifi.name')), 'Attic');
    await tester.enterText(
      find.byKey(const Key('cameraWifi.password')),
      _password,
    );
    await tapKey(tester, 'cameraWifi.join');
    await tapKey(tester, 'cameraWifi.confirm');
    expect(hub.wifiWrites, [(DemoHub.livingId, 'Attic')]);
  });

  testWidgets('a failed test says so and nothing changed', (tester) async {
    await pumpWifi(tester, _TestFails());
    await tapKey(tester, 'cameraWifi.change');
    await tapKey(tester, 'cameraWifi.network.Garden');
    await tester.enterText(
      find.byKey(const Key('cameraWifi.password')),
      _password,
    );
    await tapKey(tester, 'cameraWifi.join');
    await tapKey(tester, 'cameraWifi.confirm');
    expect(find.text("It couldn't join that network"), findsOneWidget);
    expect(find.text('Home'), findsOneWidget);
    expect(find.byKey(const Key('cameraWifi.status')), findsNothing);
  });

  testWidgets('in Phone only the hub is this phone', (tester) async {
    await registerPhoneOnly();
    await pumpWifi(tester, fakeHub());
    await tapKey(tester, 'cameraWifi.change');
    expect(find.text('Pick a network this phone is on'), findsOneWidget);
    expect(find.text('Pick a network your hub is on'), findsNothing);
    // The same switch, through the hub inside the app.
    await tapKey(tester, 'cameraWifi.network.Cafe Guest');
    await tapKey(tester, 'cameraWifi.confirm');
    expect(find.text('Joining Cafe Guest'), findsOneWidget);
  });

  testWidgets('an admin reads it, only the owner changes it', (tester) async {
    await pumpWifi(tester, fakeHub(role: HubRole.admin));
    expect(find.text('Only the owner changes these'), findsOneWidget);
    expect(find.text('Home'), findsOneWidget);
    expect(find.byKey(const Key('cameraWifi.change')), findsNothing);
  });

  testWidgets('on its cable: no signal, and the line says why', (tester) async {
    await pumpWifi(tester, _Wired());
    expect(find.text('Cable'), findsOneWidget);
    expect(find.text('Not set'), findsOneWidget);
    expect(find.byKey(const Key('cameraWifi.signal')), findsNothing);
    expect(find.text('It uses its cable while plugged in'), findsOneWidget);
  });

  testWidgets('a camera without Wi-Fi says so', (tester) async {
    tall(tester);
    final cubit = CameraWifiCubit(fakeHub(), DemoHub.yardId, pollEvery: null);
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<CameraWifiCubit>.value(
          value: cubit,
          child: const CameraWifiView(),
        ),
      ),
    );
    await cubit.load();
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('cameraWifi.unsupported')), findsOneWidget);
  });

  testWidgets('the Network page opens Wi-Fi where the camera has it', (
    tester,
  ) async {
    tall(tester);
    var opened = 0;
    final cubit = NetworkCubit(fakeHub(), DemoHub.livingId);
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<NetworkCubit>.value(
          value: cubit,
          child: NetworkView(onWifi: () => opened++),
        ),
      ),
    );
    await cubit.load();
    await tester.pumpAndSettle();
    await tapKey(tester, 'network.wifi');
    expect(opened, 1);
    // Without it, no row.
    await tester.pumpWidget(
      themedApp(
        BlocProvider<NetworkCubit>.value(
          value: cubit,
          child: const NetworkView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('network.wifi')), findsNothing);
    expect(demoNetwork(DemoHub.livingId, '').link, 'wifi');
  });

  testWidgets('Camera settings: Wi-Fi under Network, on its own without one', (
    tester,
  ) async {
    tall(tester);
    Future<void> show(AdminCapabilities admin) async {
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        themedApp(
          BlocProvider<CameraSettingsCubit>(
            create: (_) => SeededCameraSettings(
              Camera(
                id: DemoHub.livingId,
                name: 'Living Room',
                brand: 'reolink',
                host: '192.168.1.157',
                status: CameraStatus.online,
                capabilities: CameraCapabilities(admin: admin),
              ),
            ),
            child: const CameraSettingsView(),
          ),
        ),
      );
      await tester.pump();
    }

    await show(const AdminCapabilities(network: true, wifi: true));
    expect(find.byKey(const Key('cameraSettings.network')), findsOneWidget);
    expect(find.byKey(const Key('cameraSettings.wifi')), findsNothing);
    await show(const AdminCapabilities(time: true, wifi: true));
    expect(find.byKey(const Key('cameraSettings.wifi')), findsOneWidget);
    expect(find.byKey(const Key('cameraSettings.network')), findsNothing);
  });
}
