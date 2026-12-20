import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../api/hub_socket_test.dart' show FakeConnection;

typedef Handler = Future<(int, Object?)> Function(
  HubAddress a,
  RequestOptions o,
);

class FakeAdapter implements HttpClientAdapter {
  FakeAdapter(this.address, this.handler);
  final HubAddress address;
  final Handler handler;

  @override
  Future<ResponseBody> fetch(
    RequestOptions options,
    Stream<Uint8List>? requestStream,
    Future<void>? cancelFuture,
  ) async {
    final (status, body) = await handler(address, options);
    final bytes = body is Uint8List
        ? body
        : utf8.encode(body == null ? '' : jsonEncode(body));
    return ResponseBody.fromBytes(
      bytes,
      status,
      headers: {
        Headers.contentTypeHeader: [
          if (body is Uint8List) 'image/jpeg' else Headers.jsonContentType,
        ],
      },
    );
  }

  @override
  void close({bool force = false}) {}
}

Object fixture(String name) =>
    jsonDecode(File('../contracts/fixtures/hub/$name').readAsStringSync())
        as Object;

final home = PairedHub(
  id: '0192a8f0-0000-7000-8000-000000000001',
  name: 'Home',
  addresses: const [HubAddress('192.168.1.76'), HubAddress('10.0.0.9')],
  fingerprint: 'AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE',
  publicKey: 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE',
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: DateTime.utc(2026, 10, 4),
);

RealHubRepository repo(
  Handler handler, {
  void Function(HubAddress)? moved,
  void Function()? unauthorized,
  SocketConnector? connector,
  Directory? temp,
}) => RealHubRepository(
  tempDir: () async => temp ?? Directory.systemTemp,
  hub: home,
  token: 'tok',
  clientFactory: (a, {token}) => HubClient(
    address: a,
    pin: home.fingerprint,
    dio: Dio(
      BaseOptions(
        baseUrl: a.baseUri.toString(),
        headers: {'Authorization': ?(token == null ? null : 'Bearer $token')},
      ),
    )..httpClientAdapter = FakeAdapter(a, handler),
  ),
  connector: connector ?? (_) => Completer<SocketConnection>().future,
  onAddressChanged: moved,
  onUnauthorized: unauthorized,
);

DioException down(RequestOptions o) =>
    DioException.connectionError(requestOptions: o, reason: 'no route');

void main() {
  test('sends the bearer token and decodes the camera list', () async {
    String? auth;
    final r = repo((a, o) async {
      auth = o.headers['Authorization'] as String?;
      expect(o.path, '/v1/cameras');
      return (200, fixture('camera_list.json'));
    });
    final cams = await r.cameras();
    expect(auth, 'Bearer tok');
    expect(cams.valueOrNull?.single.name, 'Living Room');
    await r.dispose();
  });

  test('a 401 means the hub removed this phone', () async {
    var removed = 0;
    final r = repo(
      (a, o) async => (
        401,
        {
          'error': {'code': 'unauthorized', 'message': 'gone'},
        },
      ),
      unauthorized: () => removed++,
    );
    final links = <HubUpdate>[];
    r.updates.listen(links.add);
    final res = await r.mode();
    await Future<void>.delayed(Duration.zero);
    expect(res.failureOrNull?.kind, FailureKind.unauthorized);
    expect(removed, 1);
    expect(r.link, HubLink.unauthorized);
    expect(links, contains(const LinkChanged(HubLink.unauthorized)));
    await r.dispose();
  });

  test(
    'when the last address is gone it moves to the one that answers',
    () async {
      HubAddress? movedTo;
      final r = repo((a, o) async {
        if (a.host == '192.168.1.76') throw down(o);
        return (
          200,
          o.path == '/v1/hub' ? fixture('hub.json') : fixture('mode.json'),
        );
      }, moved: (a) => movedTo = a);
      final m = await r.mode();
      expect(m.valueOrNull?.mode, HubMode.away);
      expect(movedTo, const HubAddress('10.0.0.9'));
      expect(r.address, const HubAddress('10.0.0.9'));
      await r.dispose();
    },
  );

  test('nothing answers: offline, not a crash', () async {
    final r = repo((a, o) async => throw down(o));
    final res = await r.cameras();
    expect(res.failureOrNull?.kind, FailureKind.offline);
    expect(r.link, HubLink.offline);
    await r.dispose();
  });

  test('hub error codes map to failure kinds', () async {
    final r = repo((a, o) async => (409, fixture('error.json')));
    final res = await r.addCamera(
      const AddCameraRequest(host: '1.2.3.4', username: 'admin', password: 'x'),
    );
    expect(res.failureOrNull?.kind, FailureKind.cameraAuthFailed);
    expect(res.failureOrNull?.code, 'camera_auth_failed');
    await r.dispose();
  });

  test('event queries carry filters; snapshots come back as bytes', () async {
    late RequestOptions seen;
    final r = repo((a, o) async {
      seen = o;
      if (o.path.endsWith('/snapshot')) {
        return (200, Uint8List.fromList([1, 2, 3]));
      }
      return (200, fixture('event_page.json'));
    });
    final page = await r.events(
      cameraId: 'c1',
      kind: 'person',
      before: 'e9',
      limit: 20,
    );
    expect(seen.queryParameters, {
      'cameraId': 'c1',
      'kind': 'person',
      'before': 'e9',
      'limit': 20,
    });
    expect(
      page.valueOrNull?.nextBefore,
      '0192a8f0-0000-7000-8000-0000000000e1',
    );
    final snap = await r.snapshot('c1', stream: 'main');
    expect(seen.path, '/v1/cameras/c1/snapshot');
    expect(seen.queryParameters, {'stream': 'main'});
    expect(snap.valueOrNull, [1, 2, 3]);
    await r.dispose();
  });

  test('PTZ, siren off, live and mode bodies match the contract', () async {
    final bodies = <String, Object?>{};
    final r = repo((a, o) async {
      bodies['${o.method} ${o.path}'] = o.data;
      if (o.path.endsWith('/live')) return (200, fixture('live_answer.json'));
      if (o.path == '/v1/mode') return (200, fixture('mode.json'));
      return (204, null);
    });
    await r.ptz('c1', const PtzRequest.move(PtzDirection.leftUp, speed: 32));
    await r.ptz('c1', const PtzRequest.stop());
    await r.siren('c1', const SirenRequest.off());
    final answer = await r.startLive(
      'c1',
      const LiveOffer(stream: 'sub', sdp: 'v=0'),
    );
    await r.stopLive(answer.valueOrNull!.sessionId);
    await r.setMode(HubMode.away);
    expect(bodies['POST /v1/cameras/c1/ptz'], {'action': 'stop'});
    expect(bodies['POST /v1/cameras/c1/siren'], {'on': false});
    expect(bodies['POST /v1/cameras/c1/live'], {'stream': 'sub', 'sdp': 'v=0'});
    expect(
      bodies.keys,
      contains('DELETE /v1/live/0192a8f0-0000-7000-8000-0000000000a1'),
    );
    expect(bodies['PUT /v1/mode'], {'mode': 'away'});
    await r.dispose();
  });

  test(
    'clips download through the client to a file; finished ones are cached',
    () async {
      final temp = Directory.systemTemp.createTempSync('clips');
      var downloads = 0;
      final r = repo((a, o) async {
        downloads++;
        expect(o.path, '/v1/events/e1/clip');
        return (200, Uint8List.fromList(List.filled(64, 7)));
      }, temp: temp);
      HubEvent ev({DateTime? ended}) => HubEvent(
        id: 'e1',
        cameraId: 'c1',
        kind: 'person',
        startedAt: DateTime.utc(2026, 10, 4),
        endedAt: ended,
        hasSnapshot: true,
        hasClip: true,
      );
      final first = await r.eventClip(
        ev(ended: DateTime.utc(2026, 10, 4, 0, 1)),
      );
      final path = (first.valueOrNull! as ClipFile).path;
      expect(File(path).lengthSync(), 64);
      await r.eventClip(ev(ended: DateTime.utc(2026, 10, 4, 0, 1)));
      expect(downloads, 1, reason: 'cached');
      await r.eventClip(ev());
      expect(downloads, 2, reason: 'an ongoing clip may have grown');
      temp.deleteSync(recursive: true);
      await r.dispose();
    },
  );

  test('history videos cache by id and size, report progress, refetch while '
      'recording; thumbnails come back as bytes', () async {
    final temp = Directory.systemTemp.createTempSync('clips');
    final paths = <String>[];
    final r = repo((a, o) async {
      paths.add(o.path);
      return (200, Uint8List.fromList(List.filled(96, 3)));
    }, temp: temp);
    HubClip clip({int size = 96, bool recording = false}) => HubClip(
      id: 'k1',
      cameraId: 'c1',
      startedAt: DateTime.utc(2026, 10, 4),
      durationMs: 9000,
      sizeBytes: size,
      recording: recording,
      hasThumbnail: true,
    );
    final progress = <double>[];
    final first = await r.clipVideo(clip(), onProgress: progress.add);
    final path = (first.valueOrNull! as ClipFile).path;
    expect(File(path).lengthSync(), 96);
    expect(paths, ['/v1/clips/k1']);
    expect(progress, isNotEmpty);
    expect(progress.last, 1);
    await r.clipVideo(clip());
    expect(paths, hasLength(1), reason: 'cached');
    await r.clipVideo(clip(recording: true));
    expect(paths, hasLength(2), reason: 'a recording clip grows');
    // Trimmed in place: a new size, a new file; the old copy goes.
    final trimmed = await r.clipVideo(clip(size: 40));
    expect((trimmed.valueOrNull! as ClipFile).path, isNot(path));
    expect(File(path).existsSync(), isFalse);
    final thumb = await r.clipThumbnail('k1');
    expect(thumb.valueOrNull, hasLength(96));
    expect(paths.last, '/v1/clips/k1/thumbnail');
    temp.deleteSync(recursive: true);
    await r.dispose();
  });

  test('WebSocket messages become updates; the link goes online', () async {
    final conn = FakeConnection();
    final r = repo((a, o) async => (200, null), connector: (_) async => conn);
    final got = <HubUpdate>[];
    r.updates.listen(got.add);
    r.connect();
    await Future<void>.delayed(Duration.zero);
    conn.controller.add(
      File('../contracts/fixtures/hub/ws_event.json').readAsStringSync(),
    );
    await Future<void>.delayed(Duration.zero);
    expect(r.link, HubLink.online);
    expect(got, contains(const LinkChanged(HubLink.online)));
    expect(got.whereType<EventArrived>().single.event.kind, 'person');
    await r.dispose();
  });

  test('one request fails with live updates still open: the next answer '
      'makes the link online again', () async {
    var out = false;
    final r = repo((a, o) async {
      if (out) throw down(o);
      return (200, fixture('mode.json'));
    }, connector: (_) async => FakeConnection())..connect();
    await pumpEventQueue();
    expect(r.link, HubLink.online);
    out = true;
    await r.setMode(HubMode.away);
    expect(r.link, HubLink.offline);
    out = false;
    await r.setMode(HubMode.away);
    expect(r.link, HubLink.online);
    await r.dispose();
  });

  group('the network changed (ADR 0048)', () {
    test('at home and the hub still answers: the link stays', () async {
      var connects = 0;
      final r = repo(
        (a, o) async => (200, fixture('hub.json')),
        connector: (_) async {
          connects++;
          return FakeConnection();
        },
      )..connect();
      await Future<void>.delayed(Duration.zero);
      expect(r.link, HubLink.online);
      r.networkChanged();
      await Future<void>.delayed(const Duration(milliseconds: 20));
      expect(connects, 1);
      expect(r.link, HubLink.online);
      await r.dispose();
    });

    test("at home and it doesn't answer: reconnects now, not after two "
        'missed pings', () async {
      var connects = 0;
      final again = Completer<void>();
      var answers = true;
      final r = repo(
        (a, o) async => answers ? (200, fixture('hub.json')) : throw down(o),
        connector: (_) async {
          if (++connects == 2) again.complete();
          return FakeConnection();
        },
      )..connect();
      await Future<void>.delayed(Duration.zero);
      expect(connects, 1);
      // The phone left the Wi-Fi: the open socket looks fine but is dead.
      answers = false;
      r.networkChanged();
      // A fresh connection at once (two missed pings take 40 s).
      await again.future.timeout(const Duration(seconds: 5));
      await r.dispose();
    });
  });

  test('a ring on the WebSocket becomes a RingArrived (ADR 0023)', () async {
    final conn = FakeConnection();
    final r = repo((a, o) async => (200, null), connector: (_) async => conn);
    final got = <HubUpdate>[];
    r.updates.listen(got.add);
    r.connect();
    await Future<void>.delayed(Duration.zero);
    conn.controller.add(
      File('../contracts/fixtures/hub/ws_ring.json').readAsStringSync(),
    );
    await Future<void>.delayed(Duration.zero);
    final ring = got.whereType<RingArrived>().single;
    expect(ring.event.kind, 'visitor');
    expect(ring.cameraName, 'Front Door');
    expect(ring.quiet, isFalse);
    expect(ring.notify, isTrue, reason: 'the hub says it may alert');
    await r.dispose();
  });

  test(
    "the hub's notify reaches the updates (desktop alerts, ADR 0109)",
    () async {
      final conn = FakeConnection();
      final r = repo((a, o) async => (200, null), connector: (_) async => conn);
      final got = <HubUpdate>[];
      r.updates.listen(got.add);
      r.connect();
      await Future<void>.delayed(Duration.zero);
      String read(String name) =>
          File('../contracts/fixtures/hub/$name').readAsStringSync();
      conn.controller
        ..add(read('ws_event_notify.json'))
        ..add(read('ws_event.json'));
      await Future<void>.delayed(Duration.zero);
      final events = got.whereType<EventArrived>().toList();
      expect(events.map((e) => e.notify), [true, false]);
      await r.dispose();
    },
  );
}
