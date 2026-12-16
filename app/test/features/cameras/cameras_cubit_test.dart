import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// A demo hub whose mode change fails (hub unreachable).
class _ModeFails extends FakeHubRepository {
  _ModeFails() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<ModeState>> setMode(HubMode mode) async =>
      const Err(AppFailure(FailureKind.offline));
}

/// A demo hub that is out of reach.
class _Offline extends FakeHubRepository {
  _Offline() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<List<Camera>>> cameras() async =>
      const Err(AppFailure(FailureKind.offline));
}

void main() {
  late MemoryCameraCache cache;
  late ValueNotifier<PhoneNetwork> network;
  setUp(() => cache = MemoryCameraCache());

  CamerasCubit cubit(HubRepository hub) =>
      CamerasCubit(hub: hub, cache: cache, clock: testClock);

  // Camera settings removes it through the hub, not through this cubit
  // (the desktop's live pane, a phone's live view): the list follows.
  test('a camera removed elsewhere in the app leaves the list', () async {
    final hub = fakeHub();
    final c = cubit(hub);
    addTearDown(c.close);
    await c.start();
    expect(c.state.snapshots, contains(DemoHub.livingId));
    expect((await hub.removeCamera(DemoHub.livingId)).isOk, isTrue);
    await Future<void>.delayed(Duration.zero);
    expect(c.state.cameras.map((x) => x.id), isNot(contains(DemoHub.livingId)));
    expect(c.state.snapshots, isNot(contains(DemoHub.livingId)));
  });

  test('loads the hub, cameras, mode and a picture per online camera; caches the list', () async {
    final hub = fakeHub();
    final c = cubit(hub);
    await c.start();
    expect(c.state.status, CamerasStatus.ready);
    expect(c.state.hub?.name, 'Home');
    expect(c.state.cameras.map((x) => x.name), [
      'Living Room',
      'Front Door',
      'Backyard',
      'Garage',
    ]);
    expect(c.state.mode?.mode, HubMode.home);
    expect(c.state.snapshots.keys.toSet(), {
      DemoHub.livingId,
      DemoHub.doorId,
      DemoHub.yardId,
    });
    expect(c.state.snapshotAt[DemoHub.livingId], testNow);
    expect((await cache.read(hub.hubId)).length, 4);
    await c.close();
  });

  test(
    'shows the cached list at once and keeps it when the hub is out of reach',
    () async {
      final hub = _Offline();
      await cache.write(hub.hubId, DemoHub.cameras(testNow).take(2).toList());
      final c = cubit(hub);
      await c.start();
      expect(c.state.status, CamerasStatus.ready);
      expect(c.state.cameras, hasLength(2));
      expect(c.state.fromCache, isTrue);
      expect(c.state.failure?.kind, FailureKind.offline);
      await c.close();
    },
  );

  blocTest<CamerasCubit, CamerasState>(
    'with no cache and no hub: a failed state to retry from',
    build: () => cubit(_Offline()),
    act: (c) => c.start(),
    verify: (c) {
      expect(c.state.status, CamerasStatus.failed);
      expect(c.state.failure?.kind, FailureKind.offline);
    },
  );

  test('live updates: camera changes, new events, mode, link', () async {
    final hub = fakeHub();
    final c = cubit(hub);
    await c.start();
    final door = c.state.cameras[1];
    hub
      ..push(CameraUpdated(door.copyWith(status: CameraStatus.offline)))
      ..push(
        EventArrived(
          HubEvent(
            id: 'new',
            cameraId: DemoHub.yardId,
            kind: 'person',
            startedAt: testNow,
            hasSnapshot: true,
          ),
        ),
      )
      ..push(
        ModeChanged(
          ModeState(mode: HubMode.away, since: testNow, changedBy: 'Sam'),
        ),
      )
      ..push(const LinkChanged(HubLink.offline));
    await Future<void>.delayed(Duration.zero);
    expect(c.state.cameras[1].status, CameraStatus.offline);
    expect(c.state.cameras[2].lastEventAt, testNow);
    expect(c.state.mode?.mode, HubMode.away);
    expect(c.state.link, HubLink.offline);
    await c.close();
  });

  test('privacy mode forgets the picture; waking fetches a new one', () async {
    final hub = fakeHub();
    final c = cubit(hub);
    await c.start();
    final living = c.state.cameras.first;
    expect(c.state.snapshots, contains(living.id));
    hub.push(CameraUpdated(living.copyWith(status: CameraStatus.privacy)));
    await Future<void>.delayed(Duration.zero);
    expect(c.state.cameras.first.isPrivate, isTrue);
    expect(c.state.snapshots, isNot(contains(living.id)));
    expect(c.state.snapshotAt, isNot(contains(living.id)));
    hub.push(CameraUpdated(living));
    await Future<void>.delayed(const Duration(seconds: 1));
    expect(c.state.snapshots, contains(living.id));
    await c.close();
  });

  test('a camera back online gets a new picture at once', () async {
    final hub = _CountingSnapshots();
    final c = cubit(hub);
    await c.start();
    final door = c.state.cameras[1];
    hub.push(CameraUpdated(door.copyWith(status: CameraStatus.offline)));
    await Future<void>.delayed(Duration.zero);
    final before = hub.asked[door.id] ?? 0;
    // The network came back: the hub says connecting, then online.
    hub.push(CameraUpdated(door.copyWith(status: CameraStatus.connecting)));
    await Future<void>.delayed(Duration.zero);
    expect(hub.asked[door.id] ?? 0, before, reason: 'not while connecting');
    hub.push(CameraUpdated(door));
    await Future<void>.delayed(Duration.zero);
    expect(hub.asked[door.id], before + 1, reason: 'not at the next 10 s');
    await c.close();
  });

  group('away from home (ADR 0048)', () {
    final cameras = DemoHub.cameras(testNow).take(2).toList();
    CamerasState state({
      required List<CameraStatus> statuses,
      PhoneNetwork network = PhoneNetwork.wifi,
      bool phoneOnly = true,
      HubLink link = HubLink.online,
    }) => CamerasState(
      status: CamerasStatus.ready,
      cameras: [
        for (var i = 0; i < cameras.length; i++)
          cameras[i].copyWith(status: statuses[i]),
      ],
      link: link,
      network: network,
      phoneOnly: phoneOnly,
    );
    const off = CameraStatus.offline;
    const trying = CameraStatus.connecting;

    test('Phone only and no camera answers: away', () {
      expect(state(statuses: [off, off]).away, isTrue);
      expect(
        state(statuses: [off, trying], network: PhoneNetwork.mobile).away,
        isTrue,
        reason: 'off the Wi-Fi, cameras still trying count',
      );
      expect(
        state(statuses: [trying, trying], network: PhoneNetwork.none).away,
        isTrue,
      );
    });

    test('on a Wi-Fi, cameras being tried again are not away yet', () {
      // Getting home: the hub shows them connecting at once.
      expect(state(statuses: [off, trying]).away, isFalse);
      expect(
        state(statuses: [trying, trying], network: PhoneNetwork.other).away,
        isFalse,
      );
    });

    test('one camera answering means home', () {
      expect(state(statuses: [off, CameraStatus.online]).away, isFalse);
      expect(state(statuses: [off, CameraStatus.privacy]).away, isFalse);
      expect(state(statuses: [off, CameraStatus.authFailed]).away, isFalse);
    });

    test('a hub at home reaches cameras from anywhere: never away', () {
      expect(
        state(
          statuses: [off, off],
          network: PhoneNetwork.mobile,
          phoneOnly: false,
        ).away,
        isFalse,
      );
      // The link to the hub itself is down: its camera list is stale.
      expect(state(statuses: [off, off], link: HubLink.offline).away, isFalse);
      expect(
        const CamerasState(phoneOnly: true, link: HubLink.online).away,
        isFalse,
        reason: 'no cameras',
      );
    });

    blocTest<CamerasCubit, CamerasState>(
      'follows the phone network and whether the hub is this phone',
      build: () {
        network = ValueNotifier(PhoneNetwork.wifi);
        return CamerasCubit(
          hub: fakeHub(),
          cache: cache,
          clock: testClock,
          network: network,
          phoneOnly: () => true,
        );
      },
      act: (c) => network.value = PhoneNetwork.mobile,
      expect: () => [
        isA<CamerasState>()
            .having((s) => s.network, 'network', PhoneNetwork.mobile)
            .having((s) => s.phoneOnly, 'phone only', isTrue),
      ],
      verify: (c) => expect(c.state.phoneOnly, isTrue),
    );
  });

  test('Home/Away moves at once and sticks when the hub agrees', () async {
    final hub = fakeHub();
    final c = cubit(hub);
    await c.start();
    final future = c.setMode(HubMode.away);
    expect(c.state.mode?.mode, HubMode.away, reason: 'optimistic');
    await future;
    expect(c.state.mode?.mode, HubMode.away);
    expect((await hub.mode()).valueOrNull?.mode, HubMode.away);
    await c.close();
  });

  test(
    'Home/Away moves back with a one-shot effect when the hub refuses',
    () async {
      final c = cubit(_ModeFails());
      await c.start();
      final id = c.state.effectId;
      await c.setMode(HubMode.away);
      expect(c.state.mode?.mode, HubMode.home);
      expect(c.state.effect, CamerasEffect.modeFailed);
      expect(c.state.effectId, id + 1);
      await c.close();
    },
  );

  group('AddCameraCubit', () {
    // A reset Reolink is added with its factory login, no password asked.
    test('a typed address is tried with the factory login first', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      expect(c.manual('192.168.1.60'), isTrue);
      await c.tryFactoryLogin();
      expect(c.state.step, AddStep.done);
      expect(c.state.camera, isNotNull);
      expect(c.state.factoryLogin, isTrue, reason: 'Secure this camera next');
    });

    test('a typed port stays with the address the hub gets', () async {
      final hub = fakeHub()..securedHosts.add('192.168.1.62:8000');
      final c = AddCameraCubit(hub);
      addTearDown(c.close);
      expect(c.manual(' 192.168.1.62:8000 '), isTrue);
      expect(c.state.host, '192.168.1.62:8000');
      expect(c.manual('[fe80::5]:8899'), isTrue);
      expect(c.state.host, '[fe80::5]:8899');
      // No port typed: the bare host, each brand's own ports.
      expect(c.manual('192.168.1.62'), isTrue);
      expect(c.state.host, '192.168.1.62');
      expect(c.manual('fe80::5'), isTrue);
      expect(c.state.host, 'fe80::5');
      c.manual('192.168.1.62:8000');
      await c.tryFactoryLogin();
      expect(c.state.step, AddStep.credentials);
      await c.submit(username: 'admin', password: 'its password');
      expect(c.state.step, AddStep.done);
      expect(c.state.camera?.host, '192.168.1.62:8000');
    });

    test(
      'a refused factory login asks for the password, nothing wrong yet',
      () async {
        final hub = fakeHub()..securedHosts.add('192.168.1.61');
        final c = AddCameraCubit(hub);
        addTearDown(c.close);
        c.manual('192.168.1.61');
        await c.tryFactoryLogin();
        expect(c.state.step, AddStep.credentials);
        expect(c.state.failure, isNull);
        // Once per camera: a wrong login counts toward its lockout.
        await c.tryFactoryLogin();
        expect(c.state.step, AddStep.credentials);
        await c.submit(username: 'admin', password: 'its password');
        expect(c.state.step, AddStep.done);
        expect(c.state.factoryLogin, isFalse);
      },
    );

    test('another brand is not tried without a password', () async {
      final c = AddCameraCubit(fakeHub());
      addTearDown(c.close);
      await c.pick(
        const DiscoveredDevice(
          host: '192.168.1.70',
          brand: 'onvif',
          added: false,
        ),
      );
      await c.tryFactoryLogin();
      expect(c.state.step, AddStep.credentials);
    });

    blocTest<AddCameraCubit, AddCameraState>(
      'discovers cameras on the network',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) => c.discover(),
      verify: (c) {
        expect(c.state.step, AddStep.choose);
        expect(c.state.devices, hasLength(7));
        expect(c.state.newDevices.map((d) => d.host), [
          '192.168.1.161',
          '192.168.1.162',
          DemoHub.nvrHost,
          // Other brands, by their fingerprints (ADR 0052).
          '192.168.1.64',
          '192.168.1.70',
          '192.168.1.90',
        ]);
        expect(c.state.devices.map((d) => d.preset).whereType<String>(), [
          'hikvision',
          'tapo',
        ]);
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'an NVR lists its cameras; each chosen one becomes a camera',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        c.manual(DemoHub.nvrHost);
        await c.submit(username: 'admin', password: 'pw');
        expect(c.state.step, AddStep.channels);
        expect(c.state.device?.kind, DeviceKind.nvr);
        expect(c.state.failure, isNull);
        // Every camera that can be added is chosen to start with.
        expect(c.state.selected, {0, 1, 2});
        c
          ..toggle(1)
          // Offline and empty channels can't be chosen.
          ..toggle(3)
          ..toggle(5);
        expect(c.state.selected, {0, 2});
        await c.addChannels();
      },
      verify: (c) {
        expect(c.state.step, AddStep.done);
        expect(c.state.added.map((cam) => cam.name), ['Driveway', 'Shed']);
        expect(
          c.state.added.every((cam) => cam.host == DemoHub.nvrHost),
          isTrue,
        );
        expect(c.state.added.last.capabilities.battery, isTrue);
        expect(c.state.camera?.name, 'Driveway');
        expect(c.state.failed, 0);
      },
    );

    test('adding the NVR again shows what is already added', () async {
      final hub = fakeHub();
      final first = AddCameraCubit(hub)..manual(DemoHub.nvrHost);
      await first.submit(username: 'admin', password: 'pw');
      first.toggleAll();
      expect(first.state.selected, isEmpty, reason: 'all chosen: none');
      first.toggle(0);
      await first.addChannels();
      expect(first.state.added.single.name, 'Driveway');
      await first.close();

      final again = AddCameraCubit(hub);
      await again.discover();
      // Its address stays addable while some of its channels are.
      expect(
        again.state.newDevices.map((d) => d.host),
        contains(DemoHub.nvrHost),
      );
      again.manual(DemoHub.nvrHost);
      await again.submit(username: 'admin', password: 'pw');
      expect(again.state.device!.channels.first.added, isTrue);
      expect(again.state.selected, {1, 2});
      again.toggle(0);
      expect(again.state.selected, {1, 2}, reason: 'already added');
      again
        ..toggleAll()
        ..toggleAll();
      expect(again.state.selected, {1, 2});
      await again.close();
    });

    blocTest<AddCameraCubit, AddCameraState>(
      'a channel that fails is counted; when none could be added the '
      'picker shows why',
      build: () => AddCameraCubit(_ChannelFails(2)),
      act: (c) async {
        c.manual(DemoHub.nvrHost);
        await c.submit(username: 'admin', password: 'pw');
        c.toggle(1);
        await c.addChannels();
        expect(c.state.step, AddStep.done);
        expect(c.state.added.single.name, 'Driveway');
        expect(c.state.failed, 1);
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'only a failing channel chosen: back to the picker with the reason',
      build: () => AddCameraCubit(_ChannelFails(2)),
      act: (c) async {
        c.manual(DemoHub.nvrHost);
        await c.submit(username: 'admin', password: 'pw');
        c
          ..toggle(0)
          ..toggle(1);
        await c.addChannels();
      },
      verify: (c) {
        expect(c.state.step, AddStep.channels);
        expect(c.state.failure?.kind, FailureKind.cameraOffline);
        expect(c.state.selected, {2});
      },
    );

    test('each channel is asked for with the same login', () async {
      final requests = <AddCameraRequest>[];
      final c = AddCameraCubit(_Recording(requests))..manual(DemoHub.nvrHost);
      await c.submit(username: 'viewer', password: 'pw', name: 'Ignored');
      await c.addChannels();
      expect(requests.map((r) => r.channel), [null, 0, 1, 2]);
      expect(requests.skip(1).every((r) => r.username == 'viewer'), isTrue);
      expect(requests.skip(1).every((r) => r.password == 'pw'), isTrue);
      // The device's own names, not the one typed for a single camera.
      expect(requests.skip(1).every((r) => r.name == null), isTrue);
      await c.close();
    });

    blocTest<AddCameraCubit, AddCameraState>(
      'back from the channel picker returns to the password step',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        c.manual(DemoHub.nvrHost);
        await c.submit(username: 'admin', password: 'pw');
        c.back();
      },
      verify: (c) {
        expect(c.state.step, AddStep.credentials);
        expect(c.state.device, isNull);
        expect(c.state.selected, isEmpty);
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      'a wrong camera password comes back to the password step with the reason',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        await c.discover();
        await c.pick(c.state.newDevices.first);
        await c.submit(username: 'admin', password: 'wrong');
      },
      verify: (c) {
        expect(c.state.step, AddStep.credentials);
        expect(c.state.failure?.kind, FailureKind.cameraAuthFailed);
        expect(c.state.host, '192.168.1.161');
      },
    );

    test('a picked camera keeps the brand discovery found; a typed address '
        'leaves it to the hub', () async {
      final requests = <AddCameraRequest>[];
      final c = AddCameraCubit(_Recording(requests));
      await c.pick(
        const DiscoveredDevice(
          host: '192.0.2.170',
          brand: 'onvif',
          added: false,
        ),
      );
      await c.submit(username: 'admin', password: 'pw');
      expect(requests.single.brand, 'onvif');
      c.manual('192.168.1.171');
      await c.submit(username: 'admin', password: 'pw');
      expect(requests.last.brand, isNull);
      await c.close();
    });

    blocTest<AddCameraCubit, AddCameraState>(
      'a typed address, the right password: the camera is added',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        await c.discover();
        expect(c.manual('not an address'), isFalse);
        expect(c.manual('192.168.1.162'), isTrue);
        await c.submit(username: '', password: 'pw', name: ' Porch ');
      },
      verify: (c) {
        expect(c.state.step, AddStep.done);
        expect(c.state.camera?.name, 'Porch');
        expect(c.state.camera?.host, '192.168.1.162');
      },
    );

    blocTest<AddCameraCubit, AddCameraState>(
      '"Other camera": a plain RTSP link adds a camera without pictures',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        await c.discover();
        await c.other();
        expect(c.state.step, AddStep.brands);
        c.paste();
        await c.submitRtsp(
          mainUrl: 'http://nope',
          username: 'admin',
          password: 'pw',
        );
        expect(c.state.step, AddStep.rtsp);
        expect(c.state.failure?.code, 'bad_url');
        await c.submitRtsp(
          mainUrl: ' rtsp://192.168.1.20:554/stream1 ',
          subUrl: 'rtsp://192.168.1.20:554/stream2',
          username: 'admin',
          password: 'pw',
          name: 'Shed',
        );
      },
      verify: (c) {
        expect(c.state.step, AddStep.done);
        expect(c.state.camera?.brand, 'rtsp');
        expect(c.state.camera?.capabilities.snapshot, isFalse);
        expect(c.state.camera?.streams.single.aspectRatio, 16 / 9);
      },
    );

    test('RTSP requests carry brand and URLs, and no host', () {
      const r = AddCameraRequest.rtsp(
        mainUrl: 'rtsp://a/1',
        username: 'u',
        password: 'p',
      );
      expect(r.toJson(), {
        'host': '',
        'username': 'u',
        'password': 'p',
        'brand': 'rtsp',
        'mainUrl': 'rtsp://a/1',
      });
      expect(r.toString(), isNot(contains('p,')));
    });

    blocTest<AddCameraCubit, AddCameraState>(
      'back from the password step returns to the list',
      build: () => AddCameraCubit(fakeHub()),
      act: (c) async {
        await c.discover();
        await c.pick(c.state.newDevices.first);
        c.back();
      },
      verify: (c) => expect(c.state.step, AddStep.choose),
    );
  });
}

/// The demo hub, whose NVR channel [channel] doesn't answer.
class _ChannelFails extends FakeHubRepository {
  _ChannelFails(this.channel) : super(clock: testClock, bundle: DiskBundle());
  final int channel;

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) =>
      request.channel == channel
      ? Future.value(
          const Err(
            AppFailure(FailureKind.cameraOffline, code: 'camera_offline'),
          ),
        )
      : super.addCamera(request);
}

/// The demo hub, counting the pictures asked for per camera.
class _CountingSnapshots extends FakeHubRepository {
  _CountingSnapshots() : super(clock: testClock, bundle: DiskBundle());
  final asked = <String, int>{};

  @override
  Future<Result<Uint8List>> snapshot(String cameraId, {String stream = 'sub'}) {
    asked[cameraId] = (asked[cameraId] ?? 0) + 1;
    return super.snapshot(cameraId, stream: stream);
  }
}

/// The demo hub, keeping each add request.
class _Recording extends FakeHubRepository {
  _Recording(this.requests) : super(clock: testClock, bundle: DiskBundle());
  final List<AddCameraRequest> requests;

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}
