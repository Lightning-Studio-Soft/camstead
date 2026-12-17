import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/remote/api_tunnel.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart' show testClock;
import '../hub/real_hub_repository_test.dart' show FakeAdapter, fixture;
import 'api_tunnel_test.dart' show part;
import 'fakes.dart';

/// A hub through the helper that answers when the test says: every request
/// waits on the channel until [answerNext].
class SlowPeer extends FakeRemotePeer {
  final held = <Json>[];
  int mostAtOnce = 0;

  @override
  Future<void> send(String frame) async {
    final request = asJson(jsonDecode(frame));
    requests.add(request);
    // The session's own subscription answers at once.
    if (request['path'] == '/v1/ws') return reply(request);
    held.add(request);
    if (held.length > mostAtOnce) mostAtOnce = held.length;
  }

  void reply(Json request) {
    final path = Uri.parse(request['path'] as String).path;
    final id = request['id'] as int;
    final (int, List<int>) answer;
    if (path == '/v1/ws') {
      answer = (200, utf8.encode('{}'));
    } else if (path.endsWith('/snapshot')) {
      answer = (200, [0xff, 0xd8, 0xff, 0xd9]);
    } else if (path.endsWith('/live')) {
      answer = (200, utf8.encode(jsonEncode(fixture('live_answer.json'))));
    } else if (path == '/v1/events') {
      answer = (200, utf8.encode(jsonEncode(fixture('event_page.json'))));
    } else if (path == '/v1/cameras/$door') {
      answer = (200, utf8.encode(jsonEncode(fixture('camera.json'))));
    } else {
      answer = (404, utf8.encode(jsonEncode(fixture('error.json'))));
    }
    final (status, body) = answer;
    input.add(
      jsonEncode(
        part(
          id,
          body,
          status: status,
          type: path.endsWith('/snapshot') ? 'image/jpeg' : 'application/json',
        ),
      ),
    );
  }

  /// The hub answers the oldest request on the channel.
  void answerNext() => reply(held.removeAt(0));
}

const door = '0192a8f0-0000-7000-8000-0000000000c1';

void main() {
  test('a ring opened away from home: the camera, its video and every '
      'picture behind it load through one session, none refused as "too '
      'many tries"', () async {
    final peer = SlowPeer();
    final h = RemoteHarness(peer: peer);
    await h.prepare();
    var sessions = 0;
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.remote;
    final repo = RealHubRepository(
      hub: h.hub,
      token: 'token',
      cache: cache,
      openRemote: (_) {
        sessions++;
        return h.open();
      },
      clientFactory: (a, {token}) => HubClient(
        address: a,
        pin: h.hub.fingerprint,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(
            a,
            (_, _) => Completer<(int, Object?)>().future,
          ),
      ),
      connector: (_) => Completer<Never>().future,
      clock: testClock,
    );
    // The screens behind the camera: a picture for every tile and event.
    final pictures = [
      for (var i = 0; i < ApiTunnel.window + 24; i++) repo.snapshot('cam$i'),
    ];
    final engine = FakeLiveEngine();
    final live = LiveCubit(
      hub: repo,
      engine: engine,
      sharer: RecordingSharer(),
      clock: testClock,
      cameraId: door,
    );
    final failures = <AppFailure>[];
    final watching = live.stream.listen((s) {
      if (s.failure case final f?) failures.add(f);
    });
    final started = live.start();
    live.answer();
    // The live offer, as the WebRTC engine sends it.
    final offer = repo.startLive(
      door,
      const LiveOffer(stream: 'sub', sdp: 'v=0'),
    );
    // The hub answers one at a time, oldest first.
    for (var i = 0; i < 400 && (peer.held.isNotEmpty || i < 5); i++) {
      await pumpEventQueue();
      if (peer.held.isNotEmpty) peer.answerNext();
    }
    await started;
    expect(sessions, 1);
    expect(peer.mostAtOnce, lessThanOrEqualTo(ApiTunnel.window));
    expect(peer.requests.length, greaterThan(ApiTunnel.window));
    for (final p in await Future.wait(pictures)) {
      expect(p.isOk, isTrue, reason: '${p.failureOrNull}');
    }
    expect((await offer).isOk, isTrue);
    expect(live.state.camera?.id, door);
    expect(failures.where((f) => f.kind == FailureKind.rateLimited), isEmpty);
    // The live offer went ahead of the pictures still waiting.
    final sent = [
      for (final r in peer.requests) Uri.parse(r['path'] as String).path,
    ];
    expect(
      sent.indexOf('/v1/cameras/$door/live'),
      lessThan(sent.lastIndexWhere((p) => p.endsWith('/snapshot'))),
    );
    await watching.cancel();
    await live.close();
    await repo.dispose();
  });
}
