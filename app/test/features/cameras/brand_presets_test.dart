import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A demo hub that keeps what it was asked to add.
class _Recording extends FakeHubRepository {
  _Recording(this.requests) : super(clock: testClock, bundle: DiskBundle());
  final List<AddCameraRequest> requests;

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

/// A hub that can't reach the camera it's asked to add.
class _Offline extends FakeHubRepository {
  _Offline() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) async {
    // Long enough for the adding step to show, as a real hub's try does.
    await Future<void>.delayed(const Duration(seconds: 1));
    return const Err(
      AppFailure(FailureKind.cameraOffline, code: 'camera_offline'),
    );
  }
}

/// An older hub without the catalog.
class _NoCatalog extends FakeHubRepository {
  _NoCatalog() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CatalogResponse>> catalog() async => const Err(
    AppFailure(FailureKind.notFound, code: 'not_found', status: 404),
  );
}

BrandName _name(AddCameraCubit c, String name) =>
    c.state.catalog!.names.firstWhere((n) => n.name == name);

void main() {
  group('the brand list (ADR 0052)', () {
    test(
      "Other camera lists the hub's brands, OEM names too, and searches them",
      () async {
        final c = AddCameraCubit(fakeHub());
        addTearDown(c.close);
        await c.discover();
        await c.other();
        final s = c.state;
        expect(s.step, AddStep.brands);
        expect(s.catalog!.brands.length, demoCatalog().brands.length);
        final names = s.brandNames.map((n) => n.name).toList();
        expect(names, containsAll(['Hikvision', 'HiWatch', 'TP-Link Tapo']));
        expect(
          names,
          isNot(contains('Cisco Meraki')),
          reason: "needs a toggle in Meraki's cloud",
        );
        // By name, case aside: the start of any word.
        c.search('hi');
        expect(
          c.state.brandNames.map((n) => n.name),
          containsAll(['HiLook', 'HiWatch', 'Hikvision', 'Hiseeu']),
        );
        c.search('LINK');
        expect(
          c.state.brandNames.map((n) => n.name),
          containsAll(['D-Link', 'TP-Link Tapo', 'TP-Link VIGI']),
        );
        c.search('no such brand');
        expect(c.state.brandNames, isEmpty);
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'a search is a new state each time',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) => c
        ..search('a')
        ..search('ax'),
      expect: () => [
        const AddCameraState(query: 'a'),
        const AddCameraState(query: 'ax'),
      ],
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'a brand with one line opens its form; one with several asks which',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        await c.other();
        c.chooseBrand(_name(c, 'TP-Link Tapo'));
        expect(
          c.state.step,
          AddStep.lines,
          reason: 'cameras, dual lens, doorbells',
        );
        c.choosePreset(c.state.catalogBrand!.presets.first);
        expect(c.state.step, AddStep.preset);
        expect(c.state.preset!.id, 'tapo');
        c.back();
        expect(c.state.step, AddStep.lines);
        c.back();
        expect(c.state.step, AddStep.brands);
        c.chooseBrand(_name(c, 'Axis'));
      },
      verify: (c) {
        expect(c.state.step, AddStep.preset);
        expect(c.state.preset!.id, 'axis');
        expect(c.state.brandLabel, 'Axis');
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'an OEM name keeps its name on the form',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        await c.other();
        c.chooseBrand(_name(c, 'HiWatch'));
        c.choosePreset(c.state.catalogBrand!.presets.first);
      },
      verify: (c) {
        expect(c.state.catalogBrand!.name, 'Hikvision');
        expect(c.state.brandLabel, 'HiWatch');
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      "Reolink goes to its own driver's login",
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        c.manual('192.168.1.162');
        await c.other();
        c.chooseBrand(_name(c, 'Reolink'));
      },
      verify: (c) {
        expect(c.state.step, AddStep.credentials);
        expect(c.state.brand, 'reolink');
        expect(c.state.host, '192.168.1.162');
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'an older hub without brands still pastes links',
      build: () => AddCameraCubit(_NoCatalog()),
      act: (c) async {
        await c.other();
        expect(c.state.catalogFailure?.kind, FailureKind.notFound);
        c.paste();
      },
      verify: (c) => expect(c.state.step, AddStep.rtsp),
    );
  });

  group('adding with a preset', () {
    test('a Hikvision recorder channel is sent as the preset asks', () async {
      final requests = <AddCameraRequest>[];
      final c = AddCameraCubit(_Recording(requests));
      addTearDown(c.close);
      await c.other();
      c
        ..chooseBrand(_name(c, 'Hikvision'))
        ..choosePreset(c.state.catalog!.preset('hikvision-nvr')!);
      await c.submitPreset(
        address: ' 192.168.1.64 ',
        channel: 3,
        username: 'admin',
        password: 'pw',
      );
      expect(c.state.step, AddStep.done);
      expect(c.state.camera!.name, 'Hikvision 3');
      final r = requests.single;
      expect(
        (r.preset, r.host, r.channel, r.brand),
        ('hikvision-nvr', '192.168.1.64', 3, null),
      );
      // The same channel again.
      c
        ..chooseBrand(_name(c, 'Hikvision'))
        ..choosePreset(c.state.catalog!.preset('hikvision-nvr')!);
      await c.submitPreset(
        address: '192.168.1.64',
        channel: 3,
        username: 'admin',
        password: 'pw',
      );
      expect(c.state.step, AddStep.preset);
      expect(c.state.failure?.code, 'already_added');
    });

    // One rule on every add-camera form (2026-12-05): the password comes
    // back unless the camera refused the login.
    test('the password comes back unless the camera refused it', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await c.other();
      c.chooseBrand(_name(c, 'Axis'));
      await c.submitPreset(
        address: '192.168.1.198',
        username: 'root',
        password: 'secret',
      );
      expect(c.state.failure?.code, 'camera_offline');
      expect(c.passwordToRefill, 'secret');
      await c.submitPreset(
        address: '192.168.1.90',
        username: 'root',
        password: 'wrong',
      );
      expect(c.state.failure?.code, 'camera_auth_failed');
      expect(c.passwordToRefill, isEmpty);
    });

    test('each failure comes back to the form with its reason', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await c.other();
      c.chooseBrand(_name(c, 'Axis'));
      await c.submitPreset(
        address: 'not an address!',
        username: 'root',
        password: 'pw',
      );
      expect(c.state.failure?.code, 'bad_address');
      await c.submitPreset(
        address: '192.168.1.40',
        username: 'root',
        password: 'wrong',
      );
      expect(
        (c.state.step, c.state.failure?.code),
        (AddStep.preset, 'camera_auth_failed'),
      );
      expect(
        c.presetInput?.address,
        '192.168.1.40',
        reason: 'the form fills in again',
      );
      expect(c.presetInput?.username, 'root');
      await c.submitPreset(
        address: '192.168.1.199',
        username: 'root',
        password: 'pw',
      );
      expect(c.state.failure?.code, 'no_stream');
      await c.submitPreset(
        address: '192.168.1.198:554',
        username: 'root',
        password: 'pw',
      );
      expect(c.state.failure?.kind, FailureKind.cameraOffline);
      // Out of a recorder's range.
      c.choosePreset(c.state.catalog!.preset('dahua-nvr')!);
      await c.submitPreset(
        address: '192.168.1.108',
        channel: 999,
        username: 'admin',
        password: 'pw',
      );
      expect(c.state.failure?.code, 'bad_channel');
    });

    test('a link preset takes the pasted link and its login', () async {
      final requests = <AddCameraRequest>[];
      final c = AddCameraCubit(_Recording(requests));
      addTearDown(c.close);
      await c.other();
      c
        ..chooseBrand(_name(c, 'eufy'))
        ..choosePreset(c.state.catalog!.preset('eufy')!);
      await c.submitPreset(link: 'not a link', username: '', password: '');
      expect(c.state.failure?.code, 'bad_url');
      await c.submitPreset(
        link: 'rtsp://gen1234:Pw-5678@192.168.1.30:554/live0',
        username: '',
        password: '',
      );
      expect(c.state.step, AddStep.done);
      final r = requests.single;
      expect(r.mainUrl, 'rtsp://192.168.1.30:554/live0');
      expect((r.username, r.password, r.host), ('gen1234', 'Pw-5678', ''));
      expect(r.toJson().toString(), isNot(contains('Pw-5678@')));
      expect(c.state.camera!.host, '192.168.1.30');
    });

    test(
      'a pasted link with a login is split before it reaches the hub',
      () async {
        final requests = <AddCameraRequest>[];
        final c = AddCameraCubit(_Recording(requests));
        addTearDown(c.close);
        await c.other();
        c.paste();
        await c.submitRtsp(
          mainUrl: 'rtsp://192.168.1.10:554/user=admin&password=Xm1&channel=1&stream=0.sdp',
          username: 'admin',
          password: '',
        );
        final r = requests.single;
        expect(
          r.mainUrl,
          'rtsp://192.168.1.10:554/user={user}&password={pass}&channel=1&stream=0.sdp',
        );
        expect(r.password, 'Xm1');
      },
    );
  });

  group('discovered devices', () {
    test('one only fingerprints found opens its brand, filled in', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await c.discover();
      final hik = c.state.devices.firstWhere((d) => d.host == '192.168.1.64');
      await c.pick(hik);
      expect(c.state.step, AddStep.preset);
      expect(c.state.preset!.id, 'hikvision');
      expect(c.state.host, '192.168.1.64');
      expect(c.state.brandLabel, 'Hikvision');
    });

    test('an RTSP server of no known brand opens the brand list', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await c.discover();
      await c.pick(c.state.devices.firstWhere((d) => d.host == '192.168.1.90'));
      expect(c.state.step, AddStep.brands);
      expect(c.state.host, '192.168.1.90');
      c.chooseBrand(_name(c, 'Axis'));
      expect(c.state.host, '192.168.1.90', reason: 'its form starts with it');
    });

    // ADR 0052: an ONVIF camera asks for the usual login, its brand named.
    // A Tapo is the one exception below (its Camera Account).
    test('an ONVIF camera asks for its login and names its brand', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await c.pick(_onvifHikvision);
      expect(c.state.step, AddStep.credentials);
      expect(c.state.brand, 'onvif');
      expect(c.state.brandLabel, 'Hikvision');
      expect(c.state.foundPreset, 'hikvision');
      expect(c.state.cameraAccount, isFalse);
    });

    // The real Tapo test (2026-12-05): "admin" never works on a Tapo, its
    // login is the Camera Account made in the Tapo app.
    test('a Tapo asks for its Camera Account, with its guide', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await c.discover();
      await c.pick(c.state.devices.firstWhere((d) => d.host == '192.168.1.70'));
      expect(c.state.step, AddStep.credentials);
      expect(c.state.brand, 'onvif');
      expect(c.state.brandLabel, 'TP-Link Tapo');
      expect(c.state.foundPreset, 'tapo');
      expect(c.state.cameraAccount, isTrue);
      final guide = await c.foundBrand();
      expect(guide?.name, 'TP-Link Tapo');
      expect(guide?.brand.ready?.steps, contains('Advanced → Camera Account'));
      // Typed by address instead: no brand known, no hint.
      c.manual('192.168.1.71');
      expect(c.state.foundPreset, isNull);
      expect(c.state.cameraAccount, isFalse);
    });
  });

  group('the screens', () {
    setUp(
      () => TestWidgetsFlutterBinding.instance.platformDispatcher.views.first
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3,
    );
    tearDown(
      () => TestWidgetsFlutterBinding.instance.platformDispatcher.views.first
          .reset(),
    );

    Future<AddCameraCubit> pump(WidgetTester tester) async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const AddCameraView())),
      );
      await tester.runAsync(c.other);
      await tester.pumpAndSettle();
      return c;
    }

    testWidgets('search, a brand, its line and its form', (tester) async {
      await pump(tester);
      expect(find.text('Which brand?'), findsOneWidget);
      await tester.enterText(find.byKey(const Key('add.brandSearch')), 'hikv');
      await tester.pumpAndSettle();
      expect(find.byKey(Key(brandKey('Hikvision'))), findsOneWidget);
      expect(find.byKey(Key(brandKey('Axis'))), findsNothing);
      await tester.tap(find.byKey(Key(brandKey('Hikvision'))));
      await tester.pumpAndSettle();
      // "Get it ready" comes before the brand's lines.
      await tester.tap(find.byKey(const Key('add.ready.done')));
      await tester.pumpAndSettle();
      expect(find.text('Which kind?'), findsOneWidget);
      await tester.tap(find.byKey(const Key('add.line.hikvision-nvr')));
      await tester.pumpAndSettle();
      expect(find.text('Before you start'), findsOneWidget);
      expect(find.text("Use the recorder's login"), findsOneWidget);
      expect(find.byKey(const Key('add.presetChannel')), findsOneWidget);
      expect(find.text('5 wrong tries lock it for 30 min'), findsOneWidget);
      expect(find.text('From 1 to 64'), findsOneWidget);
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('add.presetUser')))
            .controller!
            .text,
        'admin',
      );
      await tester.enterText(
        find.byKey(const Key('add.presetAddress')),
        '192.168.1.64',
      );
      await tester.enterText(find.byKey(const Key('add.presetPassword')), 'pw');
      await tester.ensureVisible(find.byKey(const Key('add.presetSubmit')));
      await tester.tap(find.byKey(const Key('add.presetSubmit')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.done')), findsOneWidget);
      expect(find.textContaining('Hikvision 1'), findsWidgets);
    });

    // The v1 final pass (Linux): "ONVIF" found no brand. The generic ONVIF
    // and RTSP entries come up by those names.
    testWidgets('a search for ONVIF or RTSP finds the generic entries', (
      tester,
    ) async {
      final c = await pump(tester);
      await tester.enterText(find.byKey(const Key('add.brandSearch')), 'ONVIF');
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.brandNone')), findsNothing);
      expect(find.byKey(const Key('add.generic.rtsp')), findsNothing);
      await tester.tap(find.byKey(const Key('add.generic.onvif')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('add.generic.address')),
        '192.168.1.71',
      );
      await tester.tap(find.byKey(const Key('add.generic.continue')));
      await tester.runAsync(() => Future<void>.delayed(Duration.zero));
      await tester.pumpAndSettle();
      expect(c.state.host, '192.168.1.71');
      expect(
        c.state.step,
        anyOf(AddStep.credentials, AddStep.adding, AddStep.done),
      );

      c.other().ignore();
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(const Key('add.brandSearch')), 'rtsp');
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.generic.onvif')), findsNothing);
      await tester.tap(find.byKey(const Key('add.generic.rtsp')));
      await tester.pumpAndSettle();
      expect(c.state.step, AddStep.rtsp);
    });

    Future<AddCameraCubit> pumpFound(
      WidgetTester tester,
      DiscoveredDevice device,
    ) async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const AddCameraView())),
      );
      await tester.runAsync(() => c.pick(device));
      await tester.pumpAndSettle();
      return c;
    }

    String user(WidgetTester tester) => tester
        .widget<TextField>(find.byKey(const Key('add.username')))
        .controller!
        .text;

    bool canAdd(WidgetTester tester) =>
        tester
            .widget<CsButton>(find.byKey(const Key('add.submit')))
            .onPressed !=
        null;

    testWidgets('a Tapo: no admin, the Camera Account and how to make it', (
      tester,
    ) async {
      final c = await pumpFound(tester, _tapo);
      expect(user(tester), isEmpty);
      expect(find.text('Use its Tapo Camera Account'), findsOneWidget);
      expect(canAdd(tester), isFalse);
      await tester.enterText(find.byKey(const Key('add.username')), 'camstead');
      await tester.pump();
      expect(canAdd(tester), isTrue);

      await tester.tap(find.byKey(const Key('add.cameraAccountGuide')));
      await tester.runAsync(() => Future<void>.delayed(Duration.zero));
      await tester.pumpAndSettle();
      expect(find.text('Advanced → Camera Account'), findsOneWidget);
      await tester.tap(find.byKey(const Key('add.ready.done')));
      await tester.pumpAndSettle();
      expect(c.state.step, AddStep.credentials);
      expect(user(tester), 'camstead');
    });

    testWidgets('another ONVIF camera keeps admin and no Tapo hint', (
      tester,
    ) async {
      await pumpFound(tester, _onvifHikvision);
      expect(user(tester), 'admin');
      expect(find.byKey(const Key('add.cameraAccount')), findsNothing);
      expect(canAdd(tester), isTrue);
    });

    testWidgets("a pasted link's login moves to its fields", (tester) async {
      await pump(tester);
      await tester.tap(find.byKey(const Key('add.paste')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('add.rtspMain')),
        'rtsp://cam:s3cret@192.168.1.20:554/stream1',
      );
      await tester.pumpAndSettle();
      String text(String key) =>
          tester.widget<TextField>(find.byKey(Key(key))).controller!.text;
      expect(text('add.rtspMain'), 'rtsp://192.168.1.20:554/stream1');
      expect(text('add.rtspUser'), 'cam');
      expect(text('add.rtspPassword'), 's3cret');
      expect(find.text('Login moved to its own fields'), findsOneWidget);
    });

    testWidgets('a refused stream link keeps what was typed', (tester) async {
      final c = AddCameraCubit(_Offline());
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const AddCameraView())),
      );
      await tester.runAsync(c.other);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('add.paste')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('add.rtspMain')),
        'rtsp://192.168.1.20:554/main',
      );
      await tester.enterText(
        find.byKey(const Key('add.rtspSub')),
        'rtsp://192.168.1.20:554/sub',
      );
      await tester.enterText(find.byKey(const Key('add.rtspPassword')), 'pw');
      await tester.enterText(find.byKey(const Key('add.rtspName')), 'Porch');
      await tester.ensureVisible(find.byKey(const Key('add.rtspSubmit')));
      await tester.tap(find.byKey(const Key('add.rtspSubmit')));
      await tester.pumpAndSettle();
      expect(find.text('Camera is offline'), findsOneWidget);
      String text(String key) =>
          tester.widget<TextField>(find.byKey(Key(key))).controller!.text;
      expect(text('add.rtspMain'), 'rtsp://192.168.1.20:554/main');
      expect(text('add.rtspSub'), 'rtsp://192.168.1.20:554/sub');
      expect(text('add.rtspUser'), 'admin');
      expect(text('add.rtspName'), 'Porch');
      // Offline, not refused: the password stays too (2026-12-05).
      expect(text('add.rtspPassword'), 'pw');
    });

    testWidgets('a link brand asks for its link, not an address', (
      tester,
    ) async {
      final c = await pump(tester);
      c
        ..chooseBrand(_name(c, 'Ubiquiti UniFi'))
        ..choosePreset(c.state.catalog!.preset('unifi-protect-link')!);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.presetLink')), findsOneWidget);
      expect(find.byKey(const Key('add.presetAddress')), findsNothing);
      expect(find.text('Copy its link and paste it here'), findsOneWidget);
    });

    testWidgets('UniFi asks for the console and its API key, no user', (
      tester,
    ) async {
      final c = await pump(tester);
      c.chooseBrand(_name(c, 'Ubiquiti UniFi'));
      await tester.pumpAndSettle();
      expect(find.text('Which kind?'), findsOneWidget);
      await tester.tap(find.byKey(const Key('add.line.unifi-protect')));
      await tester.pumpAndSettle();
      expect(
        find.text('New API key: Settings, Control Plane, Integrations'),
        findsOneWidget,
      );
      expect(find.text('Console address'), findsOneWidget);
      expect(find.text('API key'), findsOneWidget);
      expect(find.byKey(const Key('add.presetUser')), findsNothing);
      await tester.enterText(
        find.byKey(const Key('add.presetAddress')),
        '192.168.1.1',
      );
      await tester.ensureVisible(find.byKey(const Key('add.presetSubmit')));
      await tester.tap(find.byKey(const Key('add.presetSubmit')));
      await tester.pumpAndSettle();
      expect(find.text('Paste the key from UniFi'), findsOneWidget);
      await tester.enterText(
        find.byKey(const Key('add.presetPassword')),
        'wrong',
      );
      await tester.ensureVisible(find.byKey(const Key('add.presetSubmit')));
      await tester.tap(find.byKey(const Key('add.presetSubmit')));
      await tester.pumpAndSettle();
      expect(find.text('The console refused this key'), findsOneWidget);
    });
  });

  group('Tapo with the TP-Link password (ADR 0059)', () {
    Future<AddCameraCubit> pump(WidgetTester tester) async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const AddCameraView())),
      );
      await tester.runAsync(c.other);
      await tester.pumpAndSettle();
      return c;
    }

    testWidgets('a wired camera: the Camera Account and the TP-Link password', (
      tester,
    ) async {
      final c = await pump(tester);
      c.chooseBrand(_name(c, 'TP-Link Tapo'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('add.line.tapo')));
      await tester.pumpAndSettle();
      expect(
        find.text('Tapo app, Me: Third-Party Compatibility on'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('add.presetUser')), findsOneWidget);
      expect(find.byKey(const Key('add.presetPassword')), findsOneWidget);
      expect(find.byKey(const Key('add.presetCloudPassword')), findsOneWidget);
      expect(find.text('TP-Link password'), findsOneWidget);
      expect(
        find.text('TP-Link ID password, the camera checks it at home'),
        findsOneWidget,
      );
    });

    testWidgets('a battery camera or hub: the TP-Link password alone', (
      tester,
    ) async {
      final c = await pump(tester);
      c.chooseBrand(_name(c, 'TP-Link Tapo'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('add.line.tapo-battery')));
      await tester.pumpAndSettle();
      expect(
        c.state.step,
        AddStep.preset,
        reason: 'its own form, not the login step',
      );
      expect(find.byKey(const Key('add.presetUser')), findsNothing);
      expect(find.byKey(const Key('add.presetPassword')), findsNothing);
      await tester.enterText(
        find.byKey(const Key('add.presetAddress')),
        '192.168.1.40',
      );
      await tester.ensureVisible(find.byKey(const Key('add.presetSubmit')));
      await tester.tap(find.byKey(const Key('add.presetSubmit')));
      await tester.pumpAndSettle();
      expect(find.text('Enter your TP-Link password'), findsOneWidget);
      await tester.enterText(
        find.byKey(const Key('add.presetCloudPassword')),
        'wrong',
      );
      await tester.ensureVisible(find.byKey(const Key('add.presetSubmit')));
      await tester.tap(find.byKey(const Key('add.presetSubmit')));
      await tester.pumpAndSettle();
      expect(find.text('The camera refused this password'), findsOneWidget);
    });

    test(
      "a hub's cameras are chosen, each with the TP-Link password",
      () async {
        final requests = <AddCameraRequest>[];
        final c = AddCameraCubit(_Recording(requests));
        addTearDown(c.close);
        await c.other();
        c
          ..chooseBrand(_name(c, 'TP-Link Tapo'))
          ..choosePreset(c.state.catalog!.preset('tapo-battery')!);
        await c.submitPreset(
          address: '192.168.1.40',
          username: '',
          password: '',
        );
        expect(c.state.failure?.code, 'no_cloud_password');
        expect(requests, isEmpty);
        await c.submitPreset(
          address: '192.168.1.40',
          username: '',
          password: '',
          cloudPassword: 'tp-link-pw',
        );
        expect(c.state.step, AddStep.channels);
        final asked = requests.single;
        expect(
          (asked.preset, asked.username, asked.password, asked.cloudPassword),
          ('tapo-battery', 'admin', '', 'tp-link-pw'),
        );
        await c.addChannels();
        expect(c.state.step, AddStep.done);
        expect(c.state.added.map((cam) => (cam.name, cam.brand)), [
          ('Garden', 'tapo'),
          ('Front door', 'tapo'),
        ]);
        expect(
          requests.skip(1).map((r) => (r.brand, r.channel, r.cloudPassword)),
          [('tapo', 0, 'tp-link-pw'), ('tapo', 1, 'tp-link-pw')],
        );
      },
    );

    test('a wired camera sends both logins', () async {
      final requests = <AddCameraRequest>[];
      final c = AddCameraCubit(_Recording(requests));
      addTearDown(c.close);
      await c.other();
      c
        ..chooseBrand(_name(c, 'TP-Link Tapo'))
        ..choosePreset(c.state.catalog!.preset('tapo')!);
      await c.submitPreset(
        address: '192.168.1.30',
        username: 'camaccount',
        password: 'account-pw',
        cloudPassword: 'tp-link-pw',
      );
      expect(c.state.step, AddStep.done);
      expect(
        (requests.single.username, requests.single.cloudPassword),
        ('camaccount', 'tp-link-pw'),
      );
      expect(c.state.added.single.brand, 'tapo');
    });
  });

  group('a UniFi console (ADR 0056)', () {
    test(
      'its cameras are chosen, then each goes to the unifi driver',
      () async {
        final requests = <AddCameraRequest>[];
        final c = AddCameraCubit(_Recording(requests));
        addTearDown(c.close);
        await c.other();
        c
          ..chooseBrand(_name(c, 'Ubiquiti UniFi'))
          ..choosePreset(c.state.catalog!.preset('unifi-protect')!);
        await c.submitPreset(
          address: '192.168.1.1',
          username: '',
          password: ' ',
        );
        expect(c.state.failure?.code, 'no_key');
        expect(requests, isEmpty, reason: 'an empty key goes nowhere');
        await c.submitPreset(
          address: '192.168.1.1',
          username: '',
          password: ' a-console-key ',
        );
        expect(c.state.step, AddStep.channels);
        expect(c.state.device!.channels.map((ch) => ch.name), [
          'Driveway',
          'Front door',
        ]);
        final asked = requests.single;
        expect(
          (asked.preset, asked.host, asked.username, asked.password),
          ('unifi-protect', '192.168.1.1', 'api-key', 'a-console-key'),
        );
        await c.addChannels();
        expect(c.state.step, AddStep.done);
        expect(c.state.added.map((cam) => (cam.name, cam.brand)), [
          ('Driveway', 'unifi'),
          ('Front door', 'unifi'),
        ]);
        // Each channel goes to the preset's driver, numbered from 0.
        expect(
          requests
              .skip(1)
              .map((r) => (r.brand, r.channel, r.preset, r.password)),
          [
            ('unifi', 0, null, 'a-console-key'),
            ('unifi', 1, null, 'a-console-key'),
          ],
        );
      },
    );
  });
}

/// The demo hub's Tapo, as discovery finds it.
const _tapo = DiscoveredDevice(
  host: '192.168.1.70',
  brand: 'onvif',
  name: 'TP-Link',
  model: 'C200',
  added: false,
  preset: 'tapo',
  brandName: 'TP-Link Tapo',
);

/// An ONVIF camera of another brand.
const _onvifHikvision = DiscoveredDevice(
  host: '192.168.1.71',
  brand: 'onvif',
  added: false,
  preset: 'hikvision',
  brandName: 'Hikvision',
);
