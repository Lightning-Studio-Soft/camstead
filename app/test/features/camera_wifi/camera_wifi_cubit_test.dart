import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/camera_wifi/presentation/cubit/camera_wifi_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

const String _living = DemoHub.livingId;
const _password = 'correct horse 1';

/// A hub whose camera can't join: its own test said no.
class _TestFails extends FakeHubRepository {
  _TestFails() : super(clock: testClock, bundle: DiskBundle());
  int switches = 0;
  int reads = 0;

  @override
  Future<Result<CameraWifi>> cameraWifi(String cameraId) {
    reads++;
    return super.cameraWifi(cameraId);
  }

  @override
  Future<Result<CameraWifi>> changeCameraWifi(
    String cameraId,
    WifiChange change,
  ) async {
    switches++;
    return const Err(
      AppFailure(FailureKind.unknown, code: 'wifi_test_failed', status: 409),
    );
  }
}

/// A hub whose camera was lost after a switch, until Find finds it.
class _Lost extends FakeHubRepository {
  _Lost() : super(clock: testClock, bundle: DiskBundle());
  bool found = false;
  int locates = 0;

  @override
  Future<Result<CameraWifi>> cameraWifi(String cameraId) async {
    final change = WifiChangeStatus(
      state: found ? WifiChangeState.joined : WifiChangeState.lost,
      ssid: 'Garden',
      since: testNow,
      address: found ? '192.168.1.61' : null,
    );
    return Ok(
      (found ? demoWifiOf('Garden') : demoWifiOf('Home')).copyWith(
        change: change,
      ),
    );
  }

  @override
  Future<Result<NetworkMove>> locateCamera(String cameraId) async {
    locates++;
    found = true;
    return Ok(
      NetworkMove(state: MoveState.following, from: 'x', since: testNow),
    );
  }
}

CameraWifi demoWifiOf(String ssid) => CameraWifi(
  revision: 'r-$ssid',
  link: WifiLink.wifi,
  ssid: ssid,
  signal: const WifiSignal(bars: 3, raw: 3),
  canTest: true,
  canScan: true,
);

void main() {
  group('CameraWifiCubit', () {
    blocTest<CameraWifiCubit, CameraWifiState>(
      'reads the network, signal and band',
      build: () => CameraWifiCubit(fakeHub(), _living, pollEvery: null),
      act: (c) => c.load(),
      verify: (c) {
        final w = c.state.wifi!;
        expect((w.ssid, w.signal?.bars, w.band), ('Home', 3, WifiBand.ghz2_4));
        expect(w.canTest && w.canScan, isTrue);
        expect(c.state.loading, isFalse);
        expect(c.canEdit, isTrue);
      },
    );

    blocTest<CameraWifiCubit, CameraWifiState>(
      'a camera without Wi-Fi is unsupported',
      build: () => CameraWifiCubit(fakeHub(), DemoHub.yardId, pollEvery: null),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.unsupported, isTrue),
    );

    blocTest<CameraWifiCubit, CameraWifiState>(
      'lists the networks the camera sees',
      build: () => CameraWifiCubit(fakeHub(), _living, pollEvery: null),
      act: (c) async {
        await c.load();
        await c.scan();
      },
      verify: (c) {
        expect(c.state.networks?.first.ssid, 'Home-5G');
        expect(c.state.networks?.last.secured, isFalse);
        expect(c.state.scanning, isFalse);
      },
    );

    test('a switch shows as trying, then switching, then joined', () async {
      final hub = fakeHub();
      final c = CameraWifiCubit(
        hub,
        _living,
        pollEvery: const Duration(milliseconds: 1),
      );
      addTearDown(c.close);
      await c.load();
      final seen = <CameraWifiState>[];
      final sub = c.stream.listen(seen.add);
      addTearDown(sub.cancel);
      expect(await c.change('Home-5G', _password), isTrue);
      expect(seen.first.trying, 'Home-5G');
      expect(seen.first.busy, isTrue);
      expect(c.state.wifi?.change?.state, WifiChangeState.switching);
      // The page reads again until the hub found it.
      await expectLater(
        c.stream,
        emitsThrough(
          predicate<CameraWifiState>(
            (s) => s.wifi?.change?.state == WifiChangeState.joined,
          ),
        ),
      );
      expect(c.state.wifi?.ssid, 'Home-5G');
      expect(c.state.busy, isFalse);
      // The hub got the network; nothing here kept the password.
      expect(hub.wifiWrites, [(_living, 'Home-5G')]);
      expect(seen.map((s) => s.toString()).join(), isNot(contains(_password)));
      expect(c.state.trying, isNull);
    });

    blocTest<CameraWifiCubit, CameraWifiState>(
      'what Wi-Fi refuses never reaches the hub',
      build: () => CameraWifiCubit(fakeHub(), _living, pollEvery: null),
      act: (c) async {
        await c.load();
        expect(await c.change('Home-5G', 'short'), isFalse);
        expect(await c.change('', _password), isFalse);
        expect(await c.change('x' * 33, _password), isFalse);
      },
      verify: (c) {
        expect((c.hub as FakeHubRepository).wifiWrites, isEmpty);
        expect(c.state.wifi?.change, isNull);
      },
    );

    blocTest<CameraWifiCubit, CameraWifiState>(
      'an admin reads it and can not switch it',
      build: () => CameraWifiCubit(
        fakeHub(role: HubRole.admin),
        _living,
        pollEvery: null,
      ),
      act: (c) async {
        await c.load();
        expect(await c.change('Home-5G', _password), isFalse);
      },
      verify: (c) {
        expect(c.canEdit, isFalse);
        expect(c.state.wifi?.ssid, 'Home');
        expect((c.hub as FakeHubRepository).wifiWrites, isEmpty);
      },
    );

    test(
      'a failed test is shown once, reloads, and is not sent again',
      () async {
        final hub = _TestFails();
        final c = CameraWifiCubit(hub, _living, pollEvery: null);
        addTearDown(c.close);
        await c.load();
        final effects = <(CameraWifiEffect, String?)>[];
        final sub = c.stream
            .where((s) => s.effect != null)
            .listen((s) => effects.add((s.effect!, s.failure?.code)));
        addTearDown(sub.cancel);
        expect(await c.change('Home-5G', _password), isFalse);
        await Future<void>.delayed(Duration.zero);
        // Shown once with its reason; the reload after it clears it.
        expect(effects, [(CameraWifiEffect.failed, 'wifi_test_failed')]);
        expect(c.state.failure, isNull);
        expect((hub.switches, hub.reads), (1, 2));
        expect(c.state.trying, isNull);
        expect(c.state.wifi?.ssid, 'Home');
      },
    );

    blocTest<CameraWifiCubit, CameraWifiState>(
      'a switch on a stale read says it changed',
      build: () => CameraWifiCubit(fakeHub(), _living, pollEvery: null),
      act: (c) async {
        await c.load();
        // Someone switched it meanwhile, and the hub found it there.
        final hub = c.hub as FakeHubRepository;
        await hub.changeCameraWifi(
          _living,
          WifiChange(revision: c.state.wifi!.revision, ssid: 'Garden'),
        );
        await hub.cameraWifi(_living);
        await c.change('Home-5G', _password);
      },
      verify: (c) => expect(c.state.wifi?.ssid, 'Garden'),
      expect: () => contains(
        isA<CameraWifiState>().having(
          (s) => s.effect,
          'effect',
          CameraWifiEffect.changed,
        ),
      ),
    );

    test('Find on a lost camera reads again until it is found', () async {
      final hub = _Lost();
      final c = CameraWifiCubit(
        hub,
        _living,
        pollEvery: const Duration(milliseconds: 1),
      );
      addTearDown(c.close);
      await c.load();
      expect(c.state.wifi?.change?.state, WifiChangeState.lost);
      // Lost isn't going: nothing reads by itself.
      expect(c.state.busy, isFalse);
      await c.locate();
      expect(hub.locates, 1);
      expect(c.state.wifi?.change?.state, WifiChangeState.joined);
      expect(c.state.wifi?.change?.address, '192.168.1.61');
      expect(c.state.locating, isFalse);
    });
  });

  test('the password never shows in a change', () {
    const change = WifiChange(revision: 'r', ssid: 'Home', password: _password);
    expect(change.toString(), isNot(contains(_password)));
    expect(change.toString(), isNot(contains('Home')));
    expect(change.toJson(), {
      'revision': 'r',
      'ssid': 'Home',
      'password': _password,
    });
  });

  test('names and passwords are what Wi-Fi allows', () {
    expect(WifiChange.problem('Home', ''), isNull);
    expect(WifiChange.problem('Home', 'with spaces ok'), isNull);
    expect(WifiChange.problem('Café ☕', '12345678'), isNull);
    expect(WifiChange.problem('Home', 'a' * 63), isNull);
    expect(WifiChange.problem('Home', '0123456789abcdef' * 4), isNull);
    expect(WifiChange.problem('', '12345678'), WifiProblem.name);
    expect(WifiChange.problem('☕' * 11, '12345678'), WifiProblem.name);
    expect(WifiChange.problem('Home\n', '12345678'), WifiProblem.name);
    expect(WifiChange.problem('Home', 'short'), WifiProblem.password);
    expect(WifiChange.problem('Home', 'p' * 64), WifiProblem.password);
    expect(WifiChange.problem('Home', 'pässword1'), WifiProblem.password);
  });
}
