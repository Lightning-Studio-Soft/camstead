import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../api/hub_socket_test.dart' show FakeConnection;
import 'real_hub_repository_test.dart' show FakeAdapter, Handler, fixture, home;

/// Roles, scopes and groups from the hub's side (ADR 0009).
void main() {
  RealHubRepository repo(
    Handler handler, {
    SocketConnector? connector,
    void Function(PairedHub)? learned,
  }) => RealHubRepository(
    hub: home,
    token: 'tok',
    clientFactory: (a, {token}) => HubClient(
      address: a,
      pin: home.fingerprint,
      dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
        ..httpClientAdapter = FakeAdapter(a, handler),
    ),
    connector: connector ?? (_) => Completer<SocketConnection>().future,
    onReachChanged: learned,
  );

  test('connecting reads this phone and keeps a new role', () async {
    final conn = FakeConnection();
    final learned = <PairedHub>[];
    final r = repo(
      (a, o) async => switch (o.path) {
        // A member now (it paired as the owner).
        '/v1/devices/current' => (200, fixture('device.json')),
        _ => (200, null),
      },
      connector: (_) async => conn,
      learned: learned.add,
    )..connect();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    conn.controller.add('{"type":"ping"}');
    // The read runs on its own; under load 20 ms wasn't always enough.
    for (var i = 0; i < 100 && r.role != HubRole.member; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 20));
    }
    expect(r.role, HubRole.member);
    expect(learned.single.role, HubRole.member);
    await r.dispose();
  });

  test('access and groups messages refetch, and keep the role', () async {
    final conn = FakeConnection();
    final learned = <PairedHub>[];
    final r = repo(
      // What the hub says now, as the access message does.
      (a, o) async => (200, (fixture('ws_access.json') as Map)['device']),
      connector: (_) async => conn,
      learned: learned.add,
    );
    final got = <HubUpdate>[];
    r.updates.listen(got.add);
    r.connect();
    await Future<void>.delayed(Duration.zero);
    for (final f in ['ws_access.json', 'ws_groups.json']) {
      conn.controller.add(
        File('../contracts/fixtures/hub/$f').readAsStringSync(),
      );
    }
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(got.whereType<AccessChanged>().single.device.role, HubRole.viewer);
    expect(got.whereType<GroupsChanged>().single.groups.single.name, 'Outside');
    expect(got.whereType<Resynced>(), hasLength(2));
    expect(r.role, HubRole.viewer);
    expect(learned.last.role, HubRole.viewer);
    await r.dispose();
  });

  test('people, invites and groups follow the contract', () async {
    final seen = <String>[];
    final r = repo((a, o) async {
      seen.add('${o.method} ${o.path} ${o.data ?? ''}');
      return switch (o.path) {
        '/v1/devices/d2' => (200, fixture('device.json')),
        '/v1/invites' => (200, fixture('pairing_code.json')),
        '/v1/groups' when o.method == 'GET' => (
          200,
          fixture('group_list.json'),
        ),
        '/v1/groups/order' => (200, fixture('group_list.json')),
        _ when o.path.startsWith('/v1/groups') => (
          o.method == 'DELETE' ? 204 : 200,
          o.method == 'DELETE' ? null : fixture('group.json'),
        ),
        _ => (404, null),
      };
    });
    final updated = await r.updateDevice(
      'd2',
      const DeviceAccessPatch(role: HubRole.viewer),
    );
    expect(updated.valueOrNull?.name, 'iPad');
    final invite = await r.createInvite(
      const InviteRequest(role: HubRole.guest, expiresInMinutes: 60),
    );
    expect(invite.valueOrNull?.uri, startsWith('camstead://pair'));
    expect((await r.groups()).valueOrNull, hasLength(2));
    await r.createGroup(const GroupRequest(name: 'Outside'));
    await r.updateGroup('g1', const GroupRequest(name: 'Front'));
    await r.deleteGroup('g1');
    await r.reorderGroups(['g2', 'g1']);
    expect(seen, [
      'PATCH /v1/devices/d2 {role: viewer}',
      'POST /v1/invites {role: guest, scope: {all: true, groups: [], cameras: []}, expiresInMinutes: 60}',
      'GET /v1/groups ',
      'POST /v1/groups {name: Outside, cameraIds: []}',
      'PUT /v1/groups/g1 {name: Front, cameraIds: []}',
      'DELETE /v1/groups/g1 ',
      'PUT /v1/groups/order {ids: [g2, g1]}',
    ]);
    await r.dispose();
  });
}
