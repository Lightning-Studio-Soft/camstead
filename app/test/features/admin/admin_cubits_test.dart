import 'dart:typed_data';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// A hub whose network write answer is lost: the camera took it.
class _LostNetworkWrite extends FakeHubRepository {
  _LostNetworkWrite() : super(clock: testClock, bundle: DiskBundle());
  int writes = 0;

  @override
  Future<Result<NetworkSettings>> setCameraNetwork(
    String cameraId,
    NetworkPatch patch,
  ) async {
    writes++;
    await super.setCameraNetwork(cameraId, patch);
    return const Err(AppFailure(FailureKind.offline));
  }
}

/// A hub where Secure fails: the camera kept its password.
class _SecureFails extends FakeHubRepository {
  _SecureFails() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CameraUsers>> secureCamera(String cameraId) async => const Err(
    AppFailure(FailureKind.unknown, code: 'secure_failed', status: 409),
  );
}

void main() {
  const living = DemoHub.livingId;
  const yard = DemoHub.yardId;

  group('CameraUsersCubit', () {
    blocTest<CameraUsersCubit, AdminState<CameraUsers>>(
      'loads the users with the hub login and the Secure offer',
      build: () => CameraUsersCubit(fakeHub(), living),
      act: (c) => c.load(),
      verify: (c) {
        final u = c.state.value!;
        expect(u.factoryPassword, isTrue);
        expect(u.hubUser?.name, 'admin');
        // The only admin is the hub's login: kept.
        expect(u.keeps(u.hubUser!), isTrue);
      },
    );

    blocTest<CameraUsersCubit, AdminState<CameraUsers>>(
      'adds, changes a password and deletes; never the hub login',
      build: () => CameraUsersCubit(fakeHub(), yard),
      act: (c) async {
        await c.load();
        await c.add(
          const NewCameraUser(
            name: 'kid',
            password: 's3cret-pw',
            level: UserLevel.guest,
          ),
        );
        await c.setPassword('kid', 'an0ther-pw');
        await c.delete('family');
        await c.delete('admin');
      },
      verify: (c) {
        final names = c.state.value!.users.map((u) => u.name).toList();
        expect(names, ['admin', 'kid']);
        expect(c.state.effect, AdminEffect.failed);
        expect(c.state.failure?.code, 'hub_login');
        final hub = c.hub as FakeHubRepository;
        expect(hub.adminWrites.map((w) => w.$2), [
          'userAdded',
          'userPassword',
          'userDeleted',
        ]);
      },
    );

    blocTest<CameraUsersCubit, AdminState<CameraUsers>>(
      'Secure ends the offer',
      build: () => CameraUsersCubit(fakeHub(), living),
      act: (c) async {
        await c.load();
        await c.secure();
      },
      verify: (c) {
        expect(c.state.effect, AdminEffect.secured);
        expect(c.state.value!.factoryPassword, isFalse);
      },
    );

    blocTest<CameraUsersCubit, AdminState<CameraUsers>>(
      'a failed Secure keeps the offer and says why',
      build: () => CameraUsersCubit(_SecureFails(), living),
      act: (c) async {
        await c.load();
        await c.secure();
      },
      verify: (c) {
        expect(c.state.effect, AdminEffect.failed);
        expect(c.state.failure?.code, 'secure_failed');
        expect(c.state.value!.factoryPassword, isTrue);
      },
    );

    blocTest<CameraUsersCubit, AdminState<CameraUsers>>(
      'admins read and change nothing',
      build: () => CameraUsersCubit(fakeHub(role: HubRole.admin), yard),
      act: (c) async {
        await c.load();
        await c.delete('family');
      },
      verify: (c) {
        expect(c.canEdit, isFalse);
        expect(c.state.value!.users, hasLength(2));
        expect((c.hub as FakeHubRepository).adminWrites, isEmpty);
      },
    );
  });

  group('CameraTimeCubit', () {
    blocTest<CameraTimeCubit, AdminState<CameraTime>>(
      "the phone's zone, a fixed offset, formats and the clock",
      build: () => CameraTimeCubit(
        fakeHub(),
        yard,
        timeZone: const LocalTimeZone('Europe/Paris'),
      ),
      act: (c) async {
        // Camera time from the hub off: the zone is set here (ADR 0043).
        await c.hub.setHubTime(const HubTimePatch(syncCameras: false));
        await c.load();
        expect(c.state.value!.clockOff, isTrue);
        expect(c.phoneZone, 'Europe/Paris');
        await c.usePhoneZone();
        expect(c.state.value!.utcOffsetMinutes, 60);
        await c.setOffset(-180);
        await c.setSummerTime(on: false);
        await c.setHourFormat(CameraHourFormat.h24);
        await c.setDateFormat(CameraDateFormat.dmy);
        await c.sync();
      },
      verify: (c) {
        final t = c.state.value!;
        expect(t.utcOffsetMinutes, -180);
        expect(t.dst!.enabled, isFalse);
        expect(t.hourFormat, CameraHourFormat.h24);
        expect(t.dateFormat, CameraDateFormat.dmy);
        expect(t.clockOff, isFalse);
        expect(c.state.effect, AdminEffect.synced);
        expect((c.hub as FakeHubRepository).adminWrites.map((w) => w.$2), [
          'time',
          'time',
          'time',
          'time',
          'time',
          'timeSync',
        ]);
      },
    );

    blocTest<CameraTimeCubit, AdminState<CameraTime>>(
      'nothing that changes nothing is sent',
      build: () => CameraTimeCubit(fakeHub(), living),
      act: (c) async {
        await c.load();
        await c.setHourFormat(c.state.value!.hourFormat!);
        await c.setSummerTime(on: c.state.value!.dst!.enabled);
      },
      verify: (c) => expect((c.hub as FakeHubRepository).adminWrites, isEmpty),
    );
  });

  group('FirmwareCubit', () {
    blocTest<FirmwareCubit, AdminState<Firmware>>(
      'checks online and installs a file it takes',
      build: () => FirmwareCubit(fakeHub(), living),
      act: (c) async {
        await c.load();
        expect(c.takes('IPC_NT1NA45MP.pak'), isTrue);
        expect(c.takes('firmware.zip'), isFalse);
        expect(c.takes('pak'), isFalse);
        await c.check();
        await c.install('IPC_NT1NA45MP.pak', Uint8List(200 * 1024));
      },
      verify: (c) {
        final f = c.state.value!;
        expect(f.lastCheck?.available, isFalse);
        expect(f.installing?.state, InstallState.installing);
        expect(f.busy, isTrue);
        expect(c.state.effect, AdminEffect.installing);
      },
    );
  });

  group('NetworkCubit', () {
    blocTest<NetworkCubit, AdminState<NetworkSettings>>(
      'services, UPnP off and a fixed address the hub follows',
      build: () => NetworkCubit(fakeHub(), yard),
      act: (c) async {
        await c.load();
        expect(c.portFree(ServiceKind.onvif, 8001), isTrue);
        expect(c.portFree(ServiceKind.onvif, 443), isFalse);
        await c.setService(ServiceKind.onvif, port: 8001);
        await c.upnpOff();
        // A service the hub needs: refused.
        await c.setService(ServiceKind.https, enabled: false);
        expect(c.state.effect, AdminEffect.failed);
        await c.setStatic(
          address: '192.168.1.70',
          mask: '255.255.255.0',
          gateway: '192.168.1.1',
        );
      },
      verify: (c) {
        final n = c.state.value!;
        expect(n.service(ServiceKind.onvif)?.port, 8001);
        expect(n.upnp, isFalse);
        expect(n.address, '192.168.1.70');
        expect(n.moving?.state, MoveState.moved);
        expect(c.state.effect, AdminEffect.following);
      },
    );

    test('a lost answer reloads and is never sent again', () async {
      final hub = _LostNetworkWrite();
      final c = NetworkCubit(hub, yard);
      addTearDown(c.close);
      await c.load();
      final ok = await c.upnpOff();
      expect(ok, isFalse);
      expect(hub.writes, 1);
      expect(c.state.effect, AdminEffect.failed);
      // The reload shows what the camera has: it took it.
      expect(c.state.value!.upnp, isFalse);
    });
  });

  group('RestartCubit', () {
    blocTest<RestartCubit, AdminState<bool>>(
      'restarts and resets; the reset camera leaves the hub',
      build: () => RestartCubit(fakeHub(), yard),
      act: (c) async {
        await c.load();
        await c.restart();
        expect(c.state.effect, AdminEffect.restarting);
        await c.reset();
      },
      verify: (c) async {
        expect(c.state.effect, AdminEffect.reset);
        final cameras = (await c.hub.cameras()).valueOrNull!;
        expect(cameras.any((x) => x.id == yard), isFalse);
      },
    );
  });

  group('Secure after adding', () {
    test('a camera added with its factory login is offered Secure', () async {
      final hub = fakeHub();
      final add = AddCameraCubit(hub)..manual('192.0.2.170');
      addTearDown(add.close);
      await add.submit(username: 'admin', password: '');
      expect(add.state.step, AddStep.done);
      expect(add.state.factoryLogin, isTrue);
      final id = add.state.camera!.id;
      expect((await hub.cameraUsers(id)).valueOrNull!.factoryPassword, isTrue);

      final secure = SecureCameraCubit(hub, id);
      addTearDown(secure.close);
      await secure.secure();
      expect(secure.state.$1, SecureStep.secured);
      expect((await hub.cameraUsers(id)).valueOrNull!.factoryPassword, isFalse);
    });

    test('a camera added with a password is not', () async {
      final add = AddCameraCubit(fakeHub())..manual('192.168.1.171');
      addTearDown(add.close);
      await add.submit(username: 'admin', password: 'pw');
      expect(add.state.factoryLogin, isFalse);
    });

    test('Ipv4 checks what the screens send', () {
      expect(Ipv4.parse('192.168.1.7'), [192, 168, 1, 7]);
      expect(Ipv4.parse('192.168.01.7'), isNull);
      expect(Ipv4.prefix('255.255.255.0'), 24);
      expect(Ipv4.prefix('255.0.255.0'), isNull);
      expect(
        Ipv4.hostProblem('192.168.1.60', '255.255.255.0', '192.168.1.1'),
        isNull,
      );
      expect(
        Ipv4.hostProblem('192.168.2.60', '255.255.255.0', '192.168.1.1'),
        'gateway',
      );
      expect(
        Ipv4.hostProblem('192.168.1.255', '255.255.255.0', '192.168.1.1'),
        'address',
      );
      expect(
        Ipv4.hostProblem('192.168.1.60', '255.255.255.254', '192.168.1.1'),
        'mask',
      );
    });
  });
}
