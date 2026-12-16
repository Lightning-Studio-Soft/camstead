import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cameras/domain/camera_wifi_setup.dart';
import 'package:camstead/features/cameras/domain/phone_wifi.dart';
import 'package:camstead/features/cameras/presentation/cubit/new_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/new_camera_screen.dart';
import 'package:camstead/features/cameras/provisioning/reolink_ble.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import '../../helpers/themed.dart';

/// A Bluetooth setup that ends how the test says, recording what it was
/// asked and the stages it reported.
class FakeBle implements CameraBleSetup {
  FakeBle(this.outcome);
  BleOutcome outcome;
  int runs = 0;
  final stages = <BleStage>[];
  ({String uid, String ssid, String password, String country})? lastArgs;

  @override
  Future<BleOutcome> run({
    required String uid,
    required String ssid,
    required String password,
    required String country,
    void Function(BleStage)? onStage,
  }) async {
    runs++;
    lastArgs = (uid: uid, ssid: ssid, password: password, country: country);
    for (final s in BleStage.values) {
      onStage?.call(s);
      stages.add(s);
    }
    return outcome;
  }
}

/// The hub library's rules, for tests (the real ones are Rust's,
/// `camstead_reolink::setup`, tested there and through camstead-embed).
class FakeWifiSetup implements CameraWifiSetup {
  final calls = <String>[];

  @override
  bool get available => true;

  @override
  WifiQr reolink({
    required String ssid,
    required String password,
    required String code,
  }) {
    calls.add(ssid);
    // In the order camstead_reolink::setup::wifi_qr checks them.
    if (ssid.isEmpty) throw const WifiQrException(WifiQrProblem.emptySsid);
    final c = code.trim().toUpperCase();
    if (c.length < 4 || !RegExp(r'^[A-Z0-9]+$').hasMatch(c)) {
      throw const WifiQrException(WifiQrProblem.badCode);
    }
    void chars(String s) {
      for (final r in s.runes) {
        if (r == 0x3C || r == 0x3E) {
          throw const WifiQrException(WifiQrProblem.unsupported);
        }
        if (r > 0xFF) throw const WifiQrException(WifiQrProblem.notLatin1);
      }
    }

    chars(ssid);
    if (ssid.length > 32) {
      throw const WifiQrException(WifiQrProblem.ssidTooLong);
    }
    chars(password);
    if (password.length > 64) {
      throw const WifiQrException(WifiQrProblem.passwordTooLong);
    }
    final last4 = c.substring(c.length - 4);
    return WifiQr(
      bytes: Uint8List.fromList(
        latin1.encode('<QR><S>$ssid</S><P>$password</P><C>$last4</C></QR>'),
      ),
      code: last4,
    );
  }
}

/// The phone's Wi-Fi for tests: answers what the test says (after [hold],
/// if set), counting the asks.
class FakePhoneWifi implements PhoneWifi {
  FakePhoneWifi(this.reading);
  PhoneWifiReading reading;
  Completer<void>? hold;
  int asks = 0;
  int settingsOpened = 0;

  @override
  Future<PhoneWifiReading> current() async {
    asks++;
    await hold?.future;
    return reading;
  }

  @override
  Future<void> openSettings() async => settingsOpened++;
}

/// A hub for New camera's last step: each discover answers the next of
/// [rounds] (the last repeats, after [hold] if set); adds answer
/// [addResults] by host, else [newCamera].
class FakeJoinHub extends Fake implements HubRepository {
  FakeJoinHub(this.rounds, {this.addResults = const {}});
  final List<Result<List<DiscoveredDevice>>> rounds;
  final Map<String, Result<Camera>> addResults;
  Completer<void>? hold;
  int discovers = 0;
  final adds = <AddCameraRequest>[];

  static const newCamera = Camera(
    id: 'cam-new',
    name: 'E1 Pro',
    brand: 'reolink',
    host: '192.168.1.50',
    status: CameraStatus.online,
    capabilities: CameraCapabilities(),
  );

  @override
  Future<Result<List<DiscoveredDevice>>> discover() async {
    final r = rounds[min(discovers, rounds.length - 1)];
    discovers++;
    await hold?.future;
    return r;
  }

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) async {
    adds.add(request);
    return addResults[request.host] ?? const Ok(newCamera);
  }
}

/// The reset camera, once it's on the Wi-Fi (made-up address).
const _newReolink = DiscoveredDevice(
  host: '192.168.1.50',
  brand: 'reolink',
  added: false,
  name: 'E1 Pro',
);

// Made up: never a real camera's UID.
const _uid = '0000000TESTUID42';

void main() {
  group('NewCameraCubit', () {
    blocTest<NewCameraCubit, NewCameraState>(
      'a scanned sticker gives the camera code',
      build: () => NewCameraCubit(setup: FakeWifiSetup()),
      act: (c) => c.useSticker(' 0000000testuid42 '),
      expect: () => const [
        // No provisioner here, so a full UID doesn't enable Bluetooth.
        NewCameraState(step: NewCameraStep.wifi, code: 'ID42'),
      ],
    );

    blocTest<NewCameraCubit, NewCameraState>(
      'with Bluetooth, a scanned UID enables it',
      build: () => NewCameraCubit(
        setup: FakeWifiSetup(),
        ble: FakeBle(BleOutcome.joined),
      ),
      act: (c) => c.useSticker(' 0000000testuid42 '),
      verify: (c) {
        expect(c.state.uid, '0000000TESTUID42');
        expect(c.state.canBluetooth, isTrue);
      },
    );

    blocTest<NewCameraCubit, NewCameraState>(
      "a QR that isn't a sticker stays on the sticker",
      build: () => NewCameraCubit(setup: FakeWifiSetup()),
      act: (c) => c.useSticker('https://example.com'),
      expect: () => const [NewCameraState(problem: WifiQrProblem.badCode)],
    );

    blocTest<NewCameraCubit, NewCameraState>(
      'the Wi-Fi makes the code; Latin-1 bytes, the password only in it',
      build: () => NewCameraCubit(setup: FakeWifiSetup()),
      seed: () => const NewCameraState(step: NewCameraStep.wifi, code: 'ID42'),
      act: (c) => c.makeCode(ssid: 'Café', password: 'test-pass-123'),
      verify: (c) {
        expect(c.state.step, NewCameraStep.code);
        expect(c.state.ssid, 'Café');
        expect(c.state.qr!.bytes, contains(0xE9));
        expect(
          latin1.decode(c.state.qr!.bytes),
          '<QR><S>Café</S><P>test-pass-123</P><C>ID42</C></QR>',
        );
        expect(
          c.state.props.whereType<String>(),
          isNot(contains('test-pass-123')),
        );
      },
    );

    blocTest<NewCameraCubit, NewCameraState>(
      "a name the camera can't read says why",
      build: () => NewCameraCubit(setup: FakeWifiSetup()),
      seed: () => const NewCameraState(step: NewCameraStep.wifi, code: 'ID42'),
      act: (c) => c.makeCode(ssid: 'Łódź', password: 'x'),
      expect: () => const [
        NewCameraState(
          step: NewCameraStep.wifi,
          code: 'ID42',
          ssid: 'Łódź',
          problem: WifiQrProblem.notLatin1,
        ),
      ],
    );

    test('back: the QR goes, then the sticker again', () {
      final c = NewCameraCubit(setup: FakeWifiSetup())
        ..useSticker(_uid)
        ..makeCode(ssid: 'HomeWiFi', password: 'test-pass-123');
      expect(c.state.qr, isNotNull);
      c.back();
      expect(c.state.step, NewCameraStep.wifi);
      expect(c.state.qr, isNull);
      c.back();
      expect(c.state, const NewCameraState());
    });

    test('submit: Bluetooth, then it joins and is added', () async {
      final ble = FakeBle(BleOutcome.joined);
      final hub = FakeJoinHub([
        const Ok([_newReolink]),
      ]);
      final c = NewCameraCubit(
        setup: FakeWifiSetup(),
        ble: ble,
        hub: hub,
        pollEvery: Duration.zero,
      )..useSticker(_uid);
      await c.submit(
        ssid: 'HomeWiFi',
        password: 'test-pass-123',
        country: 'US',
      );
      expect(ble.lastArgs?.uid, _uid);
      expect(ble.lastArgs?.password, 'test-pass-123');
      expect(ble.stages, BleStage.values);
      expect(c.state.step, NewCameraStep.joining);
      expect(c.state.added, FakeJoinHub.newCamera);
      // Its factory login: admin, no password.
      expect(hub.adds.single.username, 'admin');
      expect(hub.adds.single.password, '');
      // The Wi-Fi password isn't in the state.
      expect(
        c.state.props.whereType<String>(),
        isNot(contains('test-pass-123')),
      );
    });

    test('Bluetooth fails: show a QR code instead, same Wi-Fi', () async {
      final c = NewCameraCubit(
        setup: FakeWifiSetup(),
        ble: FakeBle(BleOutcome.notFound),
      )..useSticker(_uid);
      await c.submit(ssid: 'HomeWiFi', password: 'pw', country: 'US');
      expect(c.state.bleOutcome, BleOutcome.notFound);
      expect(c.state.qr, isNotNull, reason: 'the QR fallback was built');
      c.showQrInstead();
      expect(c.state.step, NewCameraStep.code);
      expect(c.state.qr!.code, 'ID42');
    });

    test('retry runs Bluetooth again', () async {
      final ble = FakeBle(BleOutcome.notFound);
      final c = NewCameraCubit(setup: FakeWifiSetup(), ble: ble)
        ..useSticker(_uid);
      await c.submit(ssid: 'Net', password: 'pw', country: 'US');
      ble.outcome = BleOutcome.rejected;
      await c.retryBluetooth();
      expect(ble.runs, 2);
      expect(c.state.bleOutcome, BleOutcome.rejected);
    });

    test('back from provisioning returns to Wi-Fi', () async {
      final c = NewCameraCubit(
        setup: FakeWifiSetup(),
        ble: FakeBle(BleOutcome.notFound),
      )..useSticker(_uid);
      await c.submit(ssid: 'Net', password: 'pw', country: 'US');
      c.back();
      expect(c.state.step, NewCameraStep.wifi);
      expect(c.state.bleOutcome, isNull);
    });

    group('joining', () {
      NewCameraCubit cubit(FakeJoinHub hub, {int tries = 5}) =>
          NewCameraCubit(
              setup: FakeWifiSetup(),
              hub: hub,
              pollEvery: Duration.zero,
              joinTries: tries,
            )
            ..useSticker(_uid)
            ..makeCode(ssid: 'HomeWiFi', password: 'pw');

      test(
        'after the QR, Find it waits until it shows up, then adds it',
        () async {
          final hub = FakeJoinHub([
            const Ok([]),
            const Ok([]),
            const Ok([_newReolink]),
          ]);
          final c = cubit(hub);
          await c.findCamera();
          expect(hub.discovers, 3);
          expect(c.state.step, NewCameraStep.joining);
          expect(c.state.added, FakeJoinHub.newCamera);
        },
      );

      test(
        'cameras already on the hub, and other brands, are left alone',
        () async {
          final hub = FakeJoinHub([
            const Ok([
              DiscoveredDevice(
                host: '192.168.1.40',
                brand: 'reolink',
                added: true,
              ),
              DiscoveredDevice(
                host: '192.168.1.41',
                brand: 'onvif',
                added: false,
              ),
              _newReolink,
            ]),
          ]);
          await cubit(hub).findCamera();
          expect(hub.adds.map((a) => a.host), ['192.168.1.50']);
        },
      );

      test(
        "one that refuses the factory login isn't it: keep looking",
        () async {
          const other = DiscoveredDevice(
            host: '192.168.1.42',
            brand: 'reolink',
            added: false,
          );
          final hub = FakeJoinHub(
            [
              const Ok([other]),
              const Ok([other, _newReolink]),
            ],
            addResults: {
              '192.168.1.42': const Err(
                AppFailure(FailureKind.cameraAuthFailed),
              ),
            },
          );
          final c = cubit(hub);
          await c.findCamera();
          expect(hub.adds.map((a) => a.host), ['192.168.1.42', '192.168.1.50']);
          expect(c.state.added, FakeJoinHub.newCamera);
        },
      );

      test('claimed by another home: Add camera takes it from there', () async {
        final hub = FakeJoinHub(
          [
            const Ok([_newReolink]),
          ],
          addResults: {
            '192.168.1.50': const Err(
              AppFailure(FailureKind.unknown, code: 'claimed'),
            ),
          },
        );
        final c = cubit(hub);
        await c.findCamera();
        expect(c.state.foundHost, '192.168.1.50');
        expect(c.state.added, isNull);
      });

      test(
        "it doesn't show up: says so, and Look again searches again",
        () async {
          final hub = FakeJoinHub([const Ok([])]);
          final c = cubit(hub, tries: 3);
          await c.findCamera();
          expect(hub.discovers, 3);
          expect(c.state.joinProblem, JoinProblem.notFound);
          await c.lookAgain();
          expect(hub.discovers, 6);
        },
      );

      test("the hub doesn't answer: says so", () async {
        final hub = FakeJoinHub([const Err(AppFailure(FailureKind.offline))]);
        final c = cubit(hub, tries: 2);
        await c.findCamera();
        expect(c.state.joinProblem, JoinProblem.hubUnreachable);
      });

      test('back stops the search', () async {
        final hub = FakeJoinHub([
          const Ok([_newReolink]),
        ])..hold = Completer<void>();
        final c = cubit(hub);
        final search = c.findCamera();
        c.back();
        hub.hold!.complete();
        await search;
        expect(c.state.step, NewCameraStep.wifi);
        expect(hub.adds, isEmpty);
      });

      test('Bluetooth: a refusal stays put; no answer goes looking', () async {
        final refused = NewCameraCubit(
          setup: FakeWifiSetup(),
          ble: FakeBle(BleOutcome.rejected),
          hub: FakeJoinHub([const Ok([])]),
          pollEvery: Duration.zero,
          joinTries: 1,
        )..useSticker(_uid);
        await refused.submit(ssid: 'Net', password: 'pw', country: 'US');
        expect(refused.state.step, NewCameraStep.provisioning);
        expect(refused.state.bleOutcome, BleOutcome.rejected);

        final silent = NewCameraCubit(
          setup: FakeWifiSetup(),
          ble: FakeBle(BleOutcome.noAnswer),
          hub: FakeJoinHub([
            const Ok([_newReolink]),
          ]),
          pollEvery: Duration.zero,
        )..useSticker(_uid);
        await silent.submit(ssid: 'Net', password: 'pw', country: 'US');
        expect(silent.state.added, FakeJoinHub.newCamera);
      });
    });

    group("the phone's Wi-Fi", () {
      NewCameraCubit cubit(FakePhoneWifi w) =>
          NewCameraCubit(setup: FakeWifiSetup(), phoneWifi: w);

      test('fills the network in after the sticker', () async {
        final c = cubit(FakePhoneWifi(const PhoneWifiReading.found('HomeWiFi')))
          ..useSticker(_uid);
        expect(c.state.wifiCheck, WifiCheck.checking);
        await pumpEventQueue();
        expect(c.state.detectedSsid, 'HomeWiFi');
        expect(c.state.usesDetectedSsid, isTrue);
      });

      test('denied: the name field, and Detect asks again', () async {
        final w = FakePhoneWifi(
          const PhoneWifiReading.failed(PhoneWifiProblem.denied),
        );
        final c = cubit(w)..useSticker(_uid);
        await pumpEventQueue();
        expect(c.state.wifiCheck, WifiCheck.denied);
        expect(c.state.usesDetectedSsid, isFalse);
        w.reading = const PhoneWifiReading.found('HomeWiFi');
        await c.detectWifi();
        expect(w.asks, 2);
        expect(c.state.usesDetectedSsid, isTrue);
      });

      test('blocked: Settings, then Detect asks again', () async {
        final w = FakePhoneWifi(
          const PhoneWifiReading.failed(PhoneWifiProblem.blocked),
        );
        final c = cubit(w)..useSticker(_uid);
        await pumpEventQueue();
        expect(c.state.wifiCheck, WifiCheck.blocked);
        await c.openWifiSettings();
        expect(w.settingsOpened, 1);
        expect(c.state.wifiCheck, WifiCheck.denied);
      });

      test('no name (not on Wi-Fi): just the name field', () async {
        final c = cubit(
          FakePhoneWifi(
            const PhoneWifiReading.failed(PhoneWifiProblem.unknown),
          ),
        )..useSticker(_uid);
        await pumpEventQueue();
        expect(c.state.wifiCheck, WifiCheck.unknown);
        expect(c.state.usesDetectedSsid, isFalse);
      });

      test(
        'Change types another network, keeping the name to start from',
        () async {
          final c = cubit(
            FakePhoneWifi(const PhoneWifiReading.found('HomeWiFi')),
          )..useSticker(_uid);
          await pumpEventQueue();
          c.typeSsid();
          expect(c.state.usesDetectedSsid, isFalse);
          expect(c.state.detectedSsid, 'HomeWiFi');
        },
      );

      test('an answer that lands after going back is dropped', () async {
        final w = FakePhoneWifi(const PhoneWifiReading.found('HomeWiFi'))
          ..hold = Completer<void>();
        final c = cubit(w)
          ..useSticker(_uid)
          ..back();
        w.hold!.complete();
        await pumpEventQueue();
        expect(c.state, const NewCameraState());
      });
    });

    test("cleanSsid: Android's quotes and its unknown answer", () {
      expect(cleanSsid('"HomeWiFi"'), 'HomeWiFi');
      expect(cleanSsid('HomeWiFi'), 'HomeWiFi');
      expect(cleanSsid('"Café 5G"'), 'Café 5G');
      expect(cleanSsid('<unknown ssid>'), isNull);
      expect(cleanSsid('""'), isNull);
      expect(cleanSsid('  '), isNull);
      expect(cleanSsid(null), isNull);
    });

    test("the fake makes the hub library's bytes and refusals "
        '(contracts/fixtures/setup/reolink_wifi_qr.json)', () {
      final f = jsonDecode(
        File('../contracts/fixtures/setup/reolink_wifi_qr.json')
            .readAsStringSync(),
      ) as Map<String, dynamic>;
      WifiQr ask(Map<String, dynamic> r) => FakeWifiSetup().reolink(
        ssid: r['ssid'] as String,
        password: r['password'] as String? ?? '',
        code: r['code'] as String,
      );
      final qr = ask(f['request'] as Map<String, dynamic>);
      final answer = f['answer'] as Map<String, dynamic>;
      expect(qr.code, answer['code']);
      expect(
        qr.bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join(),
        answer['bytesHex'],
      );
      for (final c in (f['refusals'] as List).cast<Map<String, dynamic>>()) {
        expect(
          () => ask(c['request'] as Map<String, dynamic>),
          throwsA(
            isA<WifiQrException>().having(
              (e) => 'wifiQr:${e.problem.name}',
              'error',
              c['error'],
            ),
          ),
          reason: '$c',
        );
      }
    });

    test("the library's refusals map to problems", () {
      expect(problemOf('wifiQr:notLatin1'), WifiQrProblem.notLatin1);
      expect(problemOf('wifiQr:badCode'), WifiQrProblem.badCode);
      expect(problemOf('wifiQr:whatever'), WifiQrProblem.unavailable);
      expect(problemOf('the hub panicked'), WifiQrProblem.unavailable);
    });
  });

  group('screen', () {
    setUp(() {
      GetIt.I
        ..registerSingleton<CameraWifiSetup>(FakeWifiSetup())
        ..registerSingleton<ScannerBuilder>(
          (context, onCode) => Center(
            child: TextButton(
              key: const Key('fake.scan'),
              onPressed: () => onCode(_uid),
              child: const Text('scan'),
            ),
          ),
        );
    });
    tearDown(GetIt.I.reset);

    Future<void> frames(WidgetTester t, [int n = 8]) async {
      for (var i = 0; i < n; i++) {
        await t.pump(const Duration(milliseconds: 100));
      }
    }

    testWidgets('sticker, Wi-Fi, then the code for the lens', (tester) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(themedApp(const NewCameraScreen()));
      await frames(tester);
      expect(find.text('Scan its sticker'), findsOneWidget);

      // Typed by hand, too short: says so.
      await tester.enterText(find.byKey(const Key('newCamera.typed')), 'I4');
      await tester.tap(find.byKey(const Key('newCamera.useTyped')));
      await frames(tester);
      expect(find.text("That's not a camera sticker"), findsOneWidget);

      await tester.tap(find.byKey(const Key('fake.scan')));
      await frames(tester);
      expect(find.text('Your Wi-Fi'), findsOneWidget);

      await tester.enterText(
        find.byKey(const Key('newCamera.ssid')),
        'HomeWiFi',
      );
      await tester.enterText(
        find.byKey(const Key('newCamera.password')),
        'test-pass-123',
      );
      await tester.tap(find.byKey(const Key('newCamera.submit')));
      await frames(tester);
      expect(find.text('Show it to the camera'), findsOneWidget);
      expect(find.text('Camera ID42 · HomeWiFi'), findsOneWidget);
      expect(find.byKey(const Key('newCamera.qr')), findsOneWidget);
      expect(find.textContaining('test-pass-123'), findsNothing);

      await tester.scrollUntilVisible(
        find.byKey(const Key('newCamera.edit')),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.byKey(const Key('newCamera.edit')));
      await frames(tester);
      expect(find.text('Your Wi-Fi'), findsOneWidget);
    });

    /// New camera under a router, as Add camera opens it; [result] gets
    /// what it hands back.
    GoRouter routed(FakeJoinHub hub, void Function(NewCameraResult?) result) =>
        GoRouter(
          routes: [
            GoRoute(
              path: '/',
              builder: (context, state) => Scaffold(
                body: Center(
                  child: TextButton(
                    key: const Key('open'),
                    onPressed: () async =>
                        result(await context.push<NewCameraResult>('/new')),
                    child: const Text('open'),
                  ),
                ),
              ),
            ),
            GoRoute(
              path: '/new',
              builder: (context, state) => NewCameraScreen(hub: hub),
            ),
          ],
        );

    testWidgets('with Bluetooth: set up, joined, added and handed back', (
      tester,
    ) async {
      GetIt.I.registerSingleton<CameraBleSetup>(FakeBle(BleOutcome.joined));
      final hub = FakeJoinHub([
        const Ok([_newReolink]),
      ]);
      NewCameraResult? result;
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(themedRouterApp(routed(hub, (r) => result = r)));
      await tester.tap(find.byKey(const Key('open')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('fake.scan')));
      await frames(tester);
      await tester.enterText(
        find.byKey(const Key('newCamera.ssid')),
        'HomeWiFi',
      );
      await tester.enterText(
        find.byKey(const Key('newCamera.password')),
        'test-pass-123',
      );
      await tester.tap(find.byKey(const Key('newCamera.submit')));
      await frames(tester);
      expect(
        result,
        isA<NewCameraAdded>().having((r) => r.camera.id, 'camera', 'cam-new'),
      );
      expect(find.byType(NewCameraScreen), findsNothing);
    });

    testWidgets('after the QR code, Find it waits for it on the Wi-Fi', (
      tester,
    ) async {
      final hub = FakeJoinHub([
        const Ok([]),
        const Ok([_newReolink]),
      ]);
      NewCameraResult? result;
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(themedRouterApp(routed(hub, (r) => result = r)));
      await tester.tap(find.byKey(const Key('open')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('fake.scan')));
      await frames(tester);
      await tester.enterText(
        find.byKey(const Key('newCamera.ssid')),
        'HomeWiFi',
      );
      // The button says what the code is for (finding 28).
      expect(find.text('Show code'), findsOneWidget);
      expect(find.text('The camera scans it'), findsOneWidget);
      await tester.tap(find.byKey(const Key('newCamera.submit')));
      await frames(tester);
      await tester.scrollUntilVisible(
        find.byKey(const Key('newCamera.find')),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.byKey(const Key('newCamera.find')));
      await frames(tester);
      // Still on New camera, waiting: not back to the network scan.
      expect(find.text('Joining your Wi-Fi'), findsOneWidget);
      expect(result, isNull);
      // The next look (4 s on) finds it, adds it and hands it back.
      await tester.pump(const Duration(seconds: 5));
      await frames(tester);
      expect(result, isA<NewCameraAdded>());
    });

    testWidgets("the phone's Wi-Fi fills in; only the password is typed", (
      tester,
    ) async {
      GetIt.I.registerSingleton<PhoneWifi>(
        FakePhoneWifi(const PhoneWifiReading.found('HomeWiFi')),
      );
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(themedApp(const NewCameraScreen()));
      await frames(tester);
      await tester.tap(find.byKey(const Key('fake.scan')));
      await frames(tester);
      expect(find.byKey(const Key('newCamera.detectedSsid')), findsOneWidget);
      expect(find.text('HomeWiFi'), findsOneWidget);
      expect(find.text("This phone's Wi-Fi"), findsOneWidget);
      expect(find.byKey(const Key('newCamera.ssid')), findsNothing);

      await tester.enterText(
        find.byKey(const Key('newCamera.password')),
        'test-pass-123',
      );
      await tester.tap(find.byKey(const Key('newCamera.submit')));
      await frames(tester);
      expect(find.text('Camera ID42 · HomeWiFi'), findsOneWidget);

      // Edit Wi-Fi, then Change: the name field, starting from the phone's.
      await tester.scrollUntilVisible(
        find.byKey(const Key('newCamera.edit')),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.byKey(const Key('newCamera.edit')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('newCamera.changeSsid')));
      await frames(tester);
      final field = tester.widget<TextField>(
        find.byKey(const Key('newCamera.ssid')),
      );
      expect(field.controller!.text, 'HomeWiFi');
    });
  });
}
