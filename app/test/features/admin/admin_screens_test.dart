import 'dart:typed_data';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/admin/data/firmware_file_picker.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/screens/firmware_screen.dart';
import 'package:camstead/features/admin/presentation/screens/network_screen.dart';
import 'package:camstead/features/admin/presentation/screens/restart_screen.dart';
import 'package:camstead/features/admin/presentation/screens/time_screen.dart';
import 'package:camstead/features/admin/presentation/screens/users_screen.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/camera_settings_fixtures.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

void tall(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 4200)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

Future<void> tapKey(WidgetTester tester, String key) async {
  await tester.ensureVisible(find.byKey(Key(key)));
  await tester.tap(find.byKey(Key(key)));
  await tester.pumpAndSettle();
}

void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<T> pumpView<T extends AdminCubit<Object?>>(
    WidgetTester tester,
    T cubit,
    Widget view,
  ) async {
    tall(tester);
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(BlocProvider<T>.value(value: cubit, child: view)),
    );
    await cubit.load();
    await tester.pumpAndSettle();
    return cubit;
  }

  testWidgets('Users: Secure, add a user, and the login is never offered', (
    tester,
  ) async {
    final hub = fakeHub();
    await pumpView(
      tester,
      CameraUsersCubit(hub, DemoHub.livingId),
      const UsersView(),
    );
    expect(find.byKey(const Key('admin.secureCard')), findsOneWidget);
    expect(find.text('No password: open to your Wi-Fi'), findsOneWidget);
    // With a hub, nothing is lost with the app: no Phone only line.
    expect(find.byKey(const Key('admin.secure.phoneNote')), findsNothing);
    // The hub's login: no actions.
    await tester.tap(
      find.byKey(const Key('users.user.admin')),
      warnIfMissed: false,
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('users.action.delete')), findsNothing);
    // Reolink's cloud is on: Secure offers it off too, unticked until the
    // owner ticks it (ADR 0043; the owner, 2026-10-18).
    final cloud = find.byKey(const Key('admin.secure.cloud'));
    expect(tester.widget<Switch>(cloud).value, isFalse);
    await tapKey(tester, 'admin.secure.cloud');
    expect(tester.widget<Switch>(cloud).value, isTrue);

    await tapKey(tester, 'admin.secure');
    expect(find.text('Camera secured'), findsOneWidget);
    expect(find.byKey(const Key('admin.secureCard')), findsNothing);
    expect(find.text('Only your hub knows its password'), findsOneWidget);
    expect(find.text('Only this phone knows its password'), findsNothing);

    await tapKey(tester, 'users.add');
    await tester.enterText(find.byKey(const Key('admin.user.name')), 'kid');
    await tester.enterText(find.byKey(const Key('admin.user.password')), '123');
    await tapKey(tester, 'admin.user.add');
    // Too short: said under the field, nothing sent.
    expect(find.text('6 to 31 characters, no spaces'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('admin.user.password')),
      's3cret-pw',
    );
    await tapKey(tester, 'admin.user.add');
    expect(find.byKey(const Key('users.user.kid')), findsOneWidget);
    // The password first, then the cloud off.
    expect(hub.adminWrites.map((w) => w.$2), [
      'secured',
      'network',
      'userAdded',
    ]);

    await tapKey(tester, 'users.user.kid');
    await tapKey(tester, 'users.action.delete');
    await tapKey(tester, 'users.delete.confirm');
    expect(find.byKey(const Key('users.user.kid')), findsNothing);
  });

  // Phone only (2026-10-18, the owner on iOS build 15): the hub is this
  // app. Secure says what it costs, and then that this phone knows the
  // password; no line names a hub.
  group('Phone only', () {
    setUp(registerPhoneOnly);

    testWidgets('Users: Secure, then only this phone knows the password', (
      tester,
    ) async {
      final hub = fakeHub();
      await pumpView(
        tester,
        CameraUsersCubit(hub, DemoHub.livingId),
        const UsersView(),
      );
      expect(
        find.text('Deleting the app means resetting the camera'),
        findsOneWidget,
      );
      await tapKey(tester, 'admin.secure');
      expect(find.text('Camera secured'), findsOneWidget);
      expect(find.text('Only this phone knows its password'), findsOneWidget);
      expect(find.textContaining('hub'), findsNothing);
      expect(hub.adminWrites.first.$2, 'secured');
    });

    testWidgets('a camera added with its factory login: the same words', (
      tester,
    ) async {
      tall(tester);
      final hub = fakeHub();
      final add = AddCameraCubit(hub)..manual('192.0.2.170');
      addTearDown(add.close);
      await add.submit(username: 'admin', password: '');
      await tester.pumpWidget(
        themedApp(
          BlocProvider<AddCameraCubit>.value(
            value: add,
            child: const AddCameraView(),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('admin.secure.phoneNote')), findsOneWidget);
      await tapKey(tester, 'admin.secure');
      expect(
        find.descendant(
          of: find.byKey(const Key('add.secured')),
          matching: find.text('Only this phone knows its password'),
        ),
        findsOneWidget,
      );
      expect(find.textContaining('hub'), findsNothing);
    });
  });

  testWidgets('Users: admins read, with the owner-only line', (tester) async {
    await pumpView(
      tester,
      CameraUsersCubit(fakeHub(role: HubRole.admin), DemoHub.yardId),
      const UsersView(),
    );
    expect(find.text('Only the owner changes these'), findsOneWidget);
    expect(find.byKey(const Key('users.add')), findsNothing);
    await tester.tap(
      find.byKey(const Key('users.user.family')),
      warnIfMissed: false,
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('users.action.delete')), findsNothing);
  });

  testWidgets('Time: the clock is off; sync, and a zone from the sheet', (
    tester,
  ) async {
    final hub = fakeHub();
    // Camera time from the hub off: the zone is the owner's to set here.
    await hub.setHubTime(const HubTimePatch(syncCameras: false));
    await pumpView(
      tester,
      CameraTimeCubit(
        hub,
        DemoHub.yardId,
        timeZone: const LocalTimeZone('America/New_York'),
      ),
      const TimeView(),
    );
    expect(find.text('3 min slow'), findsOneWidget);
    expect(find.text('UTC−05:00'), findsOneWidget);
    expect(find.text('Mar 2nd Sun 02:00 to Nov 1st Sun 02:00'), findsOneWidget);
    await tapKey(tester, 'time.sync');
    expect(find.text('Clock synced'), findsOneWidget);
    expect(find.text('On time'), findsOneWidget);

    await tapKey(tester, 'time.zone');
    await tester.scrollUntilVisible(
      find.byKey(const Key('time.zone.offset.60')),
      200,
      scrollable: find.byType(Scrollable).last,
    );
    await tester.tap(find.byKey(const Key('time.zone.offset.60')));
    await tester.pumpAndSettle();
    expect(find.text('UTC+01:00'), findsOneWidget);
    await tapKey(tester, 'time.hours.24');
    expect(hub.adminWrites.map((w) => w.$2), ['timeSync', 'time', 'time']);
  });

  testWidgets('Firmware: a check online, then a file behind a warning', (
    tester,
  ) async {
    final picker = FakeFirmwareFilePicker(
      PickedFirmware('IPC_NT1NA45MP.pak', Uint8List(200 * 1024)),
    );
    GetIt.I.registerSingleton<FirmwareFilePicker>(picker);
    final hub = fakeHub();
    await pumpView(
      tester,
      FirmwareCubit(hub, DemoHub.livingId),
      const FirmwareView(),
    );
    expect(find.text('v3.1.0.4417_2412122130'), findsOneWidget);
    expect(find.text("Asks Reolink's servers once"), findsOneWidget);
    await tapKey(tester, 'firmware.checkOnline');
    expect(find.text('Up to date'), findsOneWidget);

    // Not a file for this camera: said, nothing asked.
    picker.file = PickedFirmware('notes.txt', Uint8List(200 * 1024));
    await tapKey(tester, 'firmware.choose');
    expect(find.text('Not a firmware file for this camera'), findsOneWidget);
    expect(find.byKey(const Key('firmware.warning')), findsNothing);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();

    picker.file = PickedFirmware('IPC_NT1NA45MP.pak', Uint8List(200 * 1024));
    await tapKey(tester, 'firmware.choose');
    expect(find.byKey(const Key('firmware.warning')), findsOneWidget);
    // Cancel installs nothing.
    await tapKey(tester, 'firmware.cancel');
    expect(hub.adminWrites.map((w) => w.$2), ['firmwareCheck']);
    await tapKey(tester, 'firmware.choose');
    await tapKey(tester, 'firmware.install');
    expect(find.text('Installing'), findsOneWidget);
    expect(find.text('IPC_NT1NA45MP.pak'), findsOneWidget);
    expect(hub.adminWrites.map((w) => w.$2), ['firmwareCheck', 'firmware']);
    // One at a time: no second file while it installs.
    final choose = tester.widget<CsButton>(
      find.byKey(const Key('firmware.choose')),
    );
    expect(choose.onPressed, isNull);
  });

  testWidgets('Network: needed services stay, a new address is confirmed', (
    tester,
  ) async {
    final hub = fakeHub();
    await pumpView(
      tester,
      NetworkCubit(hub, DemoHub.yardId),
      const NetworkView(),
    );
    final https = tester.widget<Switch>(
      find.byKey(const Key('network.service.https.switch')),
    );
    expect(https.onChanged, isNull);
    expect(find.text('Camstead needs it'), findsNWidgets(3));
    // Reolink's cloud connection is the owner's switch (ADR 0043).
    expect(find.text('Off is safer'), findsOneWidget);

    // UPnP off: then it stays off (no switch).
    await tester.tap(find.byKey(const Key('network.upnp.switch')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('network.upnp.switch')), findsNothing);

    await tapKey(tester, 'network.mode');
    await tester.enterText(
      find.byKey(const Key('network.form.address')),
      '192.168.2.70',
    );
    await tapKey(tester, 'network.form.save');
    expect(find.byKey(const Key('network.form.problem')), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('network.form.address')),
      '192.168.1.70',
    );
    await tapKey(tester, 'network.form.save');
    expect(find.text('Move the camera?'), findsOneWidget);
    await tapKey(tester, 'network.move.confirm');
    expect(find.text('Now at 192.168.1.70'), findsOneWidget);
    expect(hub.adminWrites.map((w) => w.$2), ['network', 'network']);
  });

  testWidgets('Restart now, and a reset behind two confirmations', (
    tester,
  ) async {
    tall(tester);
    final hub = fakeHub();
    final cubit = RestartCubit(hub, DemoHub.yardId);
    addTearDown(cubit.close);
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) =>
              BlocProvider.value(value: cubit, child: const RestartView()),
        ),
        GoRoute(
          path: AppRoutes.cameras,
          builder: (_, _) => const Scaffold(body: Text('cameras')),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await cubit.load();
    await tester.pumpAndSettle();

    await tapKey(tester, 'restart.now');
    expect(find.text('Restart the camera?'), findsOneWidget);
    await tapKey(tester, 'restart.confirm');
    expect(hub.adminWrites.map((w) => w.$2), ['restart']);

    await tapKey(tester, 'restart.reset');
    expect(find.text('Reset to factory settings?'), findsOneWidget);
    await tapKey(tester, 'restart.reset.continue');
    expect(find.text('Remove it from the hub?'), findsOneWidget);
    expect(find.text('Its clips and history go too'), findsOneWidget);
    await tapKey(tester, 'restart.reset.confirm');
    expect(hub.adminWrites.map((w) => w.$2), ['restart', 'factoryReset']);
    // Gone: back to the cameras.
    expect(find.text('cameras'), findsOneWidget);
  });

  testWidgets('a reset cancelled at the second step resets nothing', (
    tester,
  ) async {
    final hub = fakeHub();
    await pumpView(
      tester,
      RestartCubit(hub, DemoHub.yardId),
      const RestartView(),
    );
    await tapKey(tester, 'restart.reset');
    await tapKey(tester, 'restart.reset.continue');
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(hub.adminWrites, isEmpty);
  });

  testWidgets('Camera settings: only the administration a camera has', (
    tester,
  ) async {
    tall(tester);
    const partial = Camera(
      id: DemoHub.livingId,
      name: 'Living Room',
      brand: 'reolink',
      host: '192.0.2.157',
      status: CameraStatus.online,
      capabilities: CameraCapabilities(
        admin: AdminCapabilities(time: true, factoryReset: true),
      ),
    );
    await tester.pumpWidget(
      themedApp(
        BlocProvider<CameraSettingsCubit>(
          create: (_) => SeededCameraSettings(partial),
          child: const CameraSettingsView(),
        ),
      ),
    );
    await tester.pump();
    for (final (row, shown) in [
      ('time', true),
      ('restart', true),
      ('users', false),
      ('firmware', false),
      ('network', false),
    ]) {
      expect(
        find.byKey(Key('cameraSettings.$row')),
        shown ? findsOneWidget : findsNothing,
        reason: row,
      );
    }
    await tester.scrollUntilVisible(
      find.byKey(const Key('cameraSettings.missing')),
      200,
      scrollable: find.byType(Scrollable).first,
    );
  });

  testWidgets('a camera added with its factory login is offered Secure', (
    tester,
  ) async {
    tall(tester);
    final hub = fakeHub();
    final add = AddCameraCubit(hub)..manual('192.0.2.170');
    addTearDown(add.close);
    await add.submit(username: 'admin', password: '');
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: add,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('admin.secureCard')), findsOneWidget);
    expect(find.byKey(const Key('admin.secure.phoneNote')), findsNothing);
    // Left unticked, Reolink's cloud stays on (ADR 0043).
    await tapKey(tester, 'admin.secure');
    expect(
      find.descendant(
        of: find.byKey(const Key('add.secured')),
        matching: find.text('Only your hub knows its password'),
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('add.cloudOff')), findsNothing);
    expect(hub.adminWrites.last.$2, 'secured');
  });

  testWidgets('Secure after adding also turns Reolink cloud off when ticked', (
    tester,
  ) async {
    tall(tester);
    final hub = fakeHub();
    final add = AddCameraCubit(hub)..manual('192.0.2.170');
    addTearDown(add.close);
    await add.submit(username: 'admin', password: '');
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: add,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Turn off Reolink cloud'), findsOneWidget);
    await tapKey(tester, 'admin.secure.cloud');
    await tapKey(tester, 'admin.secure');
    expect(find.byKey(const Key('add.cloudOff')), findsOneWidget);
    final writes = hub.adminWrites.map((w) => w.$2).toList();
    expect(writes.sublist(writes.length - 2), ['secured', 'network']);
  });

  testWidgets('the pages lock for members and viewers', (tester) async {
    Widget gate(HubRole role) => themedApp(
      Builder(
        builder: (context) => adminGate(
          context,
          fakeHub(role: role),
          title: 'Users',
          child: const Text('the page'),
        ),
      ),
    );
    for (final role in [HubRole.member, HubRole.viewer]) {
      await tester.pumpWidget(gate(role));
      expect(find.text('Only the owner changes these'), findsOneWidget);
      expect(find.text('the page'), findsNothing);
    }
    await tester.pumpWidget(gate(HubRole.admin));
    expect(find.text('the page'), findsOneWidget);
  });
}
