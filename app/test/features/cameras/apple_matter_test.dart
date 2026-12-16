import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/features/cameras/data/apple_matter.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/matter_code.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

Map<String, dynamic> _fixture(String name) {
  final j = (jsonDecode(
    File('../contracts/fixtures/matter/$name').readAsStringSync(),
  ) as Map).cast<String, dynamic>()..remove('_comment');
  return j;
}

/// Apple's sheet, as the cubit sees it.
class FakeAppleMatter implements AppleMatter {
  FakeAppleMatter({this.supported = AppleMatterSupport.supported});
  AppleMatterSupport supported;
  ApplePairing next = const AppleCancelled();
  final asked = <HubRepository>[];
  int supportAsked = 0;

  @override
  Future<AppleMatterSupport> support() async {
    supportAsked++;
    return supported;
  }

  @override
  Future<ApplePairing> pair(HubRepository hub) async {
    asked.add(hub);
    return next;
  }
}

/// A demo hub that keeps what it was asked.
class _Recording extends FakeHubRepository {
  _Recording() : super(clock: testClock, bundle: DiskBundle());
  final added = <AddCameraRequest>[];
  final renamed = <(String, String)>[];

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    added.add(request);
    return super.addCamera(request);
  }

  @override
  Future<Result<Camera>> renameCamera(String id, String name) async {
    renamed.add((id, name));
    final c = (await cameras()).valueOrNull?.firstWhere((c) => c.id == id);
    return c == null
        ? const Err(AppFailure(FailureKind.notFound))
        : Ok(c.copyWith(name: name));
  }
}

/// Matter on iOS through Apple's MatterSupport sheet (ADR 0102): the hand-off
/// with the Matter extension (`contracts/fixtures/matter/`, also read by
/// `ios/MatterTests`), the channel, and Add camera's step.
void main() {
  final results = _fixture('ios_results.json');
  String result(String key) => jsonEncode(results[key]);

  group('the hand-off', () {
    test('the target the extension reads', () {
      const t = MatterHandoffTarget(
        hubId: '0192a8f0-0000-7000-8000-000000000001',
        home: 'Home',
        urls: ['https://192.168.1.76:8443', 'https://100.64.0.7:8443'],
        pin: 'wbPGo4E8MLDE-r_UD47qiKPKm9pyg-zLR1nY_HmbhAs',
        token: 'dGVzdCB0b2tlbiwgbm90IGEgcmVhbCBvbmU',
        phoneOnly: false,
      );
      expect(t.toJson(), _fixture('ios_target.json'));
      expect(t.toString(), isNot(contains(t.token)));
    });

    test('what the extension leaves', () {
      final added = ApplePairing.parse(result('added'));
      expect(added, isA<ApplePaired>());
      added as ApplePaired;
      expect(added.camera.brand, 'matter');
      expect(added.camera.id, '0192a8f0-0000-7000-8000-0000000000d7');
      expect(added.name, 'Front door');
      expect(
        ApplePairing.parse(result('pending')),
        const ApplePending('34970112332', name: 'Front door'),
      );
      expect(
        ApplePairing.parse(result('pending')).toString(),
        isNot(contains('34970112332')),
      );
      final failed = ApplePairing.parse(result('failed'));
      expect(
        failed,
        const AppleFailed(
          AppFailure(
            FailureKind.cameraOffline,
            code: 'camera_offline',
            message: 'no Matter camera with that code answered',
            status: 409,
          ),
        ),
      );
      expect(ApplePairing.parse(result('unknown')), const AppleUnknown());
    });

    test("Apple's failures in the step's words", () {
      final l = AppLocalizationsEn();
      String? say(String code) =>
          matterError(l, AppFailure(FailureKind.unknown, code: code));
      for (final c in [
        'apple_failed',
        'apple_no_hub',
        'handoff',
        'no_result',
      ]) {
        expect(say(c), l.matterAppleStopped, reason: c);
      }
      expect(say('apple_unsupported'), l.matterAppleUnavailable);
      expect(say('matter_no_answer'), l.matterNoAnswer);
      // The hub's own codes keep their words.
      expect(say('camera_offline'), l.matterNotFound);
      expect(say('unsupported'), l.matterNotCamera);
    });

    test("the channel's own answers, and anything else", () {
      expect(
        ApplePairing.parse('{"v":1,"outcome":"cancelled"}'),
        const AppleCancelled(),
      );
      expect(
        ApplePairing.parse('{"v":1,"outcome":"unsupported"}'),
        AppleMatter.unsupported,
      );
      final apple = ApplePairing.parse(
        '{"v":1,"outcome":"failed","status":0,'
        '"error":{"code":"apple_failed","message":"HMErrorDomain 2"}}',
      );
      expect((apple as AppleFailed).failure.code, 'apple_failed');
      expect(apple.failure.status, isNull);
      for (final bad in [null, '', 'nope', '{"v":2,"outcome":"unknown"}']) {
        expect(
          (ApplePairing.parse(bad) as AppleFailed).failure.code,
          'apple_failed',
          reason: '$bad',
        );
      }
    });
  });

  group('the target for a hub', () {
    RealHubRepository repo(PairedHub hub, {bool onDevice = false}) =>
        RealHubRepository(
          hub: hub,
          token: 'tok',
          onDevice: onDevice,
          connector: (_) => Completer<SocketConnection>().future,
        );
    final paired = PairedHub(
      id: 'hub-1',
      name: 'Home',
      addresses: const [HubAddress('192.168.1.76'), HubAddress('10.0.0.9')],
      vpnAddresses: const [HubAddress('100.64.0.7')],
      fingerprint: 'pin',
      publicKey: 'key',
      deviceId: 'd1',
      role: HubRole.owner,
      pairedAt: DateTime.utc(2026, 10, 25),
    );

    test("a paired hub: its home network, then the VPN, and this phone's "
        'token', () async {
      final r = repo(paired);
      addTearDown(r.dispose);
      final t = await matterTargetFor(r, (id) async => 'token-of-$id');
      expect(
        t,
        const MatterHandoffTarget(
          hubId: 'hub-1',
          home: 'Home',
          urls: [
            'https://192.168.1.76:8443',
            'https://10.0.0.9:8443',
            'https://100.64.0.7:8443',
          ],
          pin: 'pin',
          token: 'token-of-hub-1',
          phoneOnly: false,
        ),
      );
    });

    test('the hub inside the app: loopback alone', () async {
      final r = repo(
        PairedHub(
          id: 'phone',
          name: 'This phone',
          addresses: const [
            HubAddress('127.0.0.1', 47443),
            HubAddress('192.168.1.40'),
          ],
          fingerprint: 'pin',
          publicKey: 'key',
          deviceId: 'd1',
          role: HubRole.owner,
          pairedAt: DateTime.utc(2026, 10, 25),
        ),
        onDevice: true,
      );
      addTearDown(r.dispose);
      final t = await matterTargetFor(r, (_) async => 'tok');
      expect(t!.urls, ['https://127.0.0.1:47443']);
      expect(t.phoneOnly, isTrue);
    });

    test('no token, or the demo: no target', () async {
      final r = repo(paired);
      addTearDown(r.dispose);
      expect(await matterTargetFor(r, (_) async => null), isNull);
      expect(await matterTargetFor(fakeHub(), (_) async => 'tok'), isNull);
    });
  });

  group('the channel', () {
    TestWidgetsFlutterBinding.ensureInitialized();
    const channel = MethodChannel(PlatformAppleMatter.channelName);
    final calls = <MethodCall>[];
    Object? Function(MethodCall) answer = (_) => null;
    setUp(() {
      calls.clear();
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, (call) async {
            calls.add(call);
            final a = answer(call);
            if (a is PlatformException) throw a;
            return a;
          });
    });
    tearDown(
      () => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, null),
    );

    const target = MatterHandoffTarget(
      hubId: 'hub-1',
      home: 'Home',
      urls: ['https://192.168.1.76:8443'],
      pin: 'pin',
      token: 'tok',
      phoneOnly: false,
    );
    PlatformAppleMatter apple({MatterHandoffTarget? to = target}) =>
        PlatformAppleMatter(targetFor: (_) async => to);
    final real = _NotDemo();

    test('whether this iPhone has MatterSupport', () async {
      for (final (said, support) in [
        ('supported', AppleMatterSupport.supported),
        ('old', AppleMatterSupport.oldIos),
        ('unavailable', AppleMatterSupport.unavailable),
        (null, AppleMatterSupport.unavailable),
      ]) {
        answer = (_) => said;
        expect(await apple().support(), support, reason: '$said');
      }
      answer = (_) => PlatformException(code: 'x');
      expect(await apple().support(), AppleMatterSupport.unavailable);
    });

    test('pair hands the target over and reads the answer', () async {
      answer = (_) => result('pending');
      final r = await apple().pair(real);
      expect(r, const ApplePending('34970112332', name: 'Front door'));
      final call = calls.single;
      expect(call.method, 'pair');
      expect(
        jsonDecode((call.arguments as Map)['target'] as String),
        target.toJson(),
      );
    });

    test('a channel that fails, or no hub to reach', () async {
      answer = (_) => PlatformException(code: 'bad_target');
      expect(
        ((await apple().pair(real)) as AppleFailed).failure.code,
        'apple_failed',
      );
      calls.clear();
      expect(
        ((await apple(to: null).pair(real)) as AppleFailed).failure.code,
        'apple_no_hub',
      );
      expect(calls, isEmpty);
    });

    test("the demo never opens Apple's sheet: its code stands in", () async {
      expect(
        await apple().pair(fakeHub()),
        const ApplePending(DemoHub.matterCode),
      );
      expect(calls, isEmpty);
    });
  });

  group('Add camera, Matter on iOS', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
    });
    tearDown(GetIt.I.reset);

    Future<AddCameraCubit> atMatter(
      HubRepository hub,
      FakeAppleMatter apple,
    ) async {
      final c = AddCameraCubit(hub, apple: apple);
      await c.discover();
      await c.other();
      c.chooseBrand(
        c.state.catalog!.names.firstWhere((n) => n.name == 'Matter'),
      );
      await Future<void>.delayed(Duration.zero);
      return c;
    }

    test("the Matter step asks whether Apple's sheet is there", () async {
      final c = await atMatter(_Recording(), FakeAppleMatter());
      addTearDown(c.close);
      expect(c.pairsWithApple, isTrue);
      expect(c.state.step, AddStep.setupCode);
      expect(c.state.appleMatter, AppleMatterSupport.supported);
      expect(AddCameraCubit(fakeHub()).pairsWithApple, isFalse);
    });

    test("the hub took it in the sheet: renamed to the sheet's name", () async {
      final hub = _Recording();
      final apple = FakeAppleMatter();
      final c = await atMatter(hub, apple);
      addTearDown(c.close);
      // The demo hub holds it, as the real one would by now.
      await hub.addCamera(
        const AddCameraRequest.preset(
          preset: 'matter',
          host: '',
          username: '',
          password: '',
          matterCode: DemoHub.matterCode,
        ),
      );
      final held = (await hub.cameras()).valueOrNull!.last;
      apple.next = ApplePaired(held, name: 'Front door');
      await c.pairWithApple();
      expect(apple.asked.single, hub);
      expect(hub.renamed.single, (held.id, 'Front door'));
      expect(c.state.step, AddStep.done);
      expect(c.state.camera!.name, 'Front door');
    });

    test('the same name: no rename', () async {
      final hub = _Recording();
      final apple = FakeAppleMatter();
      final c = await atMatter(hub, apple);
      addTearDown(c.close);
      final camera = Camera.fromJson(
        ((results['added'] as Map)['camera'] as Map).cast<String, dynamic>(),
      );
      apple.next = ApplePaired(camera, name: camera.name);
      await c.pairWithApple();
      expect(hub.renamed, isEmpty);
      expect(c.state.step, AddStep.done);
      expect(c.state.camera, camera);
    });

    test('pending: the app adds it with the code, kept nowhere', () async {
      final hub = _Recording();
      final apple = FakeAppleMatter()
        ..next = const ApplePending(DemoHub.matterCode, name: 'Front door');
      final c = await atMatter(hub, apple);
      addTearDown(c.close);
      await c.pairWithApple();
      final r = hub.added.single;
      expect(r.matterCode, DemoHub.matterCode);
      expect(r.preset, 'matter');
      expect(r.name, 'Front door');
      expect(c.state.step, AddStep.done);
      expect(c.state.camera!.brand, 'matter');
      expect(c.state.toString(), isNot(contains(DemoHub.matterCode)));
    });

    test(
      'a failure, a closed sheet and no answer go back to the step',
      () async {
        final hub = _Recording();
        final apple = FakeAppleMatter();
        final c = await atMatter(hub, apple);
        addTearDown(c.close);
        const offline = AppFailure(
          FailureKind.cameraOffline,
          code: 'camera_offline',
          status: 409,
        );
        apple.next = const AppleFailed(offline);
        await c.pairWithApple();
        expect((c.state.step, c.state.failure), (AddStep.setupCode, offline));
        apple.next = const AppleCancelled();
        await c.pairWithApple();
        expect((c.state.step, c.state.failure), (AddStep.setupCode, null));
        apple.next = const AppleUnknown();
        await c.pairWithApple();
        expect(c.state.failure, AddCameraCubit.noAnswer);
        expect(hub.added, isEmpty);
        c.back();
        expect(c.state.step, AddStep.brands);
      },
    );

    test('the hub inside the iPhone app: Matter listed, needs a hub', () async {
      // Its catalog has no Matter (no driver there, ADR 0102).
      final hub = _NoMatter();
      final apple = FakeAppleMatter();
      final c = AddCameraCubit(hub, apple: apple, phoneHub: true);
      addTearDown(c.close);
      await c.discover();
      await c.other();
      final matter = c.state.catalog!.names.where((n) => n.name == 'Matter');
      expect(matter, hasLength(1));
      c.chooseBrand(matter.single);
      await Future<void>.delayed(Duration.zero);
      expect(c.state.step, AddStep.setupCode);
      expect(c.state.appleMatter, AppleMatterSupport.needsHub);
      expect(apple.supportAsked, 0);
      await c.pairWithApple();
      expect(apple.asked, isEmpty);
      expect(hub.added, isEmpty);
    });

    test('a paired hub, or Android, gets no extra Matter row', () async {
      // A paired hub without Matter (an older one): nothing added.
      final paired = AddCameraCubit(_NoMatter(), apple: FakeAppleMatter());
      addTearDown(paired.close);
      await paired.other();
      expect(
        paired.state.catalog!.names.where((n) => n.name == 'Matter'),
        isEmpty,
      );
      // Android's own hub (no Apple): nothing added either.
      final android = AddCameraCubit(_NoMatter(), phoneHub: true);
      addTearDown(android.close);
      await android.other();
      expect(
        android.state.catalog!.names.where((n) => n.name == 'Matter'),
        isEmpty,
      );
      // A hub that has Matter keeps its own row, once.
      final phone = AddCameraCubit(
        _Recording(),
        apple: FakeAppleMatter(),
        phoneHub: true,
      );
      addTearDown(phone.close);
      await phone.other();
      expect(
        phone.state.catalog!.names.where((n) => n.name == 'Matter'),
        hasLength(1),
      );
    });

    testWidgets('Phone only on iPhone: one line, no button', (tester) async {
      final c = await tester.runAsync(() async {
        final c = AddCameraCubit(
          _NoMatter(),
          apple: FakeAppleMatter(),
          phoneHub: true,
        );
        await c.other();
        c.chooseBrand(
          c.state.catalog!.names.firstWhere((n) => n.name == 'Matter'),
        );
        await Future<void>.delayed(Duration.zero);
        return c;
      });
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c!, child: const AddCameraView())),
      );
      await tester.pumpAndSettle();
      expect(find.text('Matter needs a hub on iPhone'), findsOneWidget);
      expect(find.byKey(const Key('add.matterApplePair')), findsNothing);
      await c.close();
    });

    test('below iOS 16.1 nothing opens', () async {
      final apple = FakeAppleMatter(supported: AppleMatterSupport.oldIos);
      final c = await atMatter(_Recording(), apple);
      addTearDown(c.close);
      expect(c.state.appleMatter, AppleMatterSupport.oldIos);
      await c.pairWithApple();
      expect(apple.asked, isEmpty);
      expect(c.state.step, AddStep.setupCode);
    });

    testWidgets("Start pairing opens Apple's sheet and the camera is added", (
      tester,
    ) async {
      final hub = _Recording();
      final apple = FakeAppleMatter()
        ..next = const ApplePending(DemoHub.matterCode);
      final c = await tester.runAsync(() => atMatter(hub, apple));
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c!, child: const AddCameraView())),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.matterAppleTitle')), findsOneWidget);
      expect(find.byKey(const Key('add.matterAppleSetup')), findsOneWidget);
      // No code field on iOS.
      expect(find.byKey(const Key('add.matterCode')), findsNothing);
      await tester.tap(find.byKey(const Key('add.matterApplePair')));
      await tester.pumpAndSettle();
      expect(apple.asked, hasLength(1));
      expect(c.state.step, AddStep.done);
      await c.close();
    });

    testWidgets('below iOS 16.1: one line, no button', (tester) async {
      final apple = FakeAppleMatter(supported: AppleMatterSupport.oldIos);
      final c = await tester.runAsync(() => atMatter(_Recording(), apple));
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c!, child: const AddCameraView())),
      );
      await tester.pumpAndSettle();
      expect(find.text('Matter needs iOS 16.1 or later'), findsOneWidget);
      expect(find.byKey(const Key('add.matterApplePair')), findsNothing);
      await c.close();
    });

    testWidgets('a failure says why under the step', (tester) async {
      final apple = FakeAppleMatter()
        ..next = const AppleFailed(
          AppFailure(FailureKind.unknown, code: 'apple_failed'),
        );
      final c = await tester.runAsync(() => atMatter(_Recording(), apple));
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c!, child: const AddCameraView())),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('add.matterApplePair')));
      await tester.pumpAndSettle();
      expect(find.text("Apple's setup stopped. Try again"), findsOneWidget);
      await c.close();
    });
  });
}

/// The hub inside the iPhone app (ADR 0102): no Matter driver, so no Matter
/// in its catalog.
class _NoMatter extends _Recording {
  @override
  Future<Result<CatalogResponse>> catalog() async {
    final r = await super.catalog();
    return r.map(
      (c) => CatalogResponse([
        for (final b in c.brands)
          if (!b.presets.any((p) => p.driver == 'matter')) b,
      ]),
    );
  }
}

/// Any hub that isn't the demo.
class _NotDemo extends FakeHubRepository {
  _NotDemo() : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isDemo => false;
}
