import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/live/data/webrtc_live_engine.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

import '../../helpers/fakes.dart';

/// flutter_webrtc on Android, as far as the transceiver race goes
/// (docs/qa/2026-10-18-webrtc-race): while a connection sets its answer,
/// its signaling thread lists the transceivers once per received track
/// (`onAddTrack`), and a track lookup from Dart lists them too. Any lookup
/// in that window counts as an [overlaps]; the real plugin can abort there.
class FakePlugin {
  final peers = <FakePeer>[];
  int overlaps = 0;
  final calls = <String>[];

  bool get anyAddingTracks => peers.any((p) => p.addingTracks);
}

class FakeTrack extends Fake implements MediaStreamTrack {
  FakeTrack(this.plugin, this.id, this.kind, {this.peer});
  final FakePlugin plugin;
  final FakePeer? peer;
  @override
  final String id;
  @override
  final String kind;
  bool _enabled = true;
  bool stopped = false;

  @override
  bool get enabled => _enabled;

  @override
  set enabled(bool value) {
    // A remote track is found through its connection's transceivers.
    if (peer?.addingTracks ?? false) plugin.overlaps++;
    plugin.calls.add('$id enabled $value');
    _enabled = value;
  }

  @override
  Future<void> stop() async => stopped = true;
}

class FakeStream extends Fake implements MediaStream {
  FakeStream(this.id, [this.tracks = const []]);
  @override
  final String id;
  final List<FakeTrack> tracks;
  int disposed = 0;

  @override
  String get ownerTag => 'pc';

  @override
  List<MediaStreamTrack> getTracks() => tracks;

  @override
  List<MediaStreamTrack> getAudioTracks() =>
      tracks.where((t) => t.kind == 'audio').toList();

  @override
  Future<void> dispose() async => disposed++;
}

/// A stream of our own, for a track whose answer named none (no msid).
class FakeLocalStream extends FakeStream {
  FakeLocalStream(this.plugin, String id) : super(id, []);
  final FakePlugin plugin;
  final added = <String>[];

  @override
  String get ownerTag => 'local';

  @override
  Future<void> addTrack(
    MediaStreamTrack track, {
    bool addToNative = true,
  }) async {
    // The plugin finds the track with `getTrackForId(id, null)`: through
    // every connection's transceivers.
    if (plugin.anyAddingTracks) plugin.overlaps++;
    plugin.calls.add('addTrack ${track.id}');
    added.add(track.id!);
  }
}

class FakeSender extends Fake implements RTCRtpSender {
  FakeSender(this.plugin);
  final FakePlugin plugin;
  final tracks = <String?>[];

  @override
  Future<void> replaceTrack(MediaStreamTrack? track) async {
    plugin.calls.add('replaceTrack ${track?.id}');
    tracks.add(track?.id);
  }
}

class FakeTransceiver extends Fake implements RTCRtpTransceiver {
  FakeTransceiver(this.sender, {this.plugin, this.name = ''});
  @override
  final FakeSender sender;
  final FakePlugin? plugin;
  final String name;

  /// The codec preferences set, in order (ADR 0049).
  List<String>? preferred;

  @override
  Future<void> setCodecPreferences(List<RTCRtpCodecCapability> codecs) async {
    plugin?.calls.add('$name setCodecPreferences');
    preferred = [for (final c in codecs) c.mimeType];
  }
}

class FakePeer extends Fake implements RTCPeerConnection {
  FakePeer(this.plugin, this.name) {
    plugin.peers.add(this);
    video = FakeTrack(plugin, '$name-video', 'video', peer: this);
    audio = FakeTrack(plugin, '$name-audio', 'audio', peer: this);
  }

  final FakePlugin plugin;
  final String name;
  late final FakeTrack video;
  late final FakeTrack audio;
  late final remote = FakeStream('$name-stream', [video, audio]);
  late final audioSender = FakeSender(plugin);

  /// setRemoteDescription is adding its tracks.
  bool addingTracks = false;

  /// The answer names no stream (no msid).
  bool noMsid = false;

  /// What the offer asked for, and the transceivers added.
  Map<String, dynamic>? offerConstraints;
  final kinds = <RTCRtpMediaType?>[];
  final addedTransceivers = <FakeTransceiver>[];

  /// Holds setRemoteDescription after its first track, when set.
  Completer<void>? holdAnswer;

  /// Holds getStats, when set.
  Completer<void>? holdStats;
  int inFlight = 0;
  int stats = 0;
  int closed = 0;
  int disposed = 0;
  bool answered = false;

  @override
  dynamic Function(RTCTrackEvent event)? onTrack;
  @override
  dynamic Function(RTCIceConnectionState state)? onIceConnectionState;
  @override
  dynamic Function(RTCPeerConnectionState state)? onConnectionState;

  Future<T> _call<T>(String what, Future<T> Function() body) async {
    plugin.calls.add('$name $what');
    inFlight++;
    try {
      return await body();
    } finally {
      inFlight--;
    }
  }

  @override
  RTCIceGatheringState? get iceGatheringState =>
      RTCIceGatheringState.RTCIceGatheringStateComplete;

  @override
  Future<RTCRtpTransceiver> addTransceiver({
    MediaStreamTrack? track,
    RTCRtpMediaType? kind,
    RTCRtpTransceiverInit? init,
  }) => _call('addTransceiver', () async {
    kinds.add(kind);
    final t = FakeTransceiver(audioSender, plugin: plugin, name: name);
    addedTransceivers.add(t);
    return t;
  });

  @override
  Future<RTCSessionDescription> createOffer([
    Map<String, dynamic> constraints = const {},
  ]) => _call('createOffer', () async {
    offerConstraints = constraints;
    return RTCSessionDescription('v=0', 'offer');
  });

  @override
  Future<void> setLocalDescription(RTCSessionDescription description) =>
      _call('setLocalDescription', () async {});

  @override
  Future<RTCSessionDescription?> getLocalDescription() => _call(
    'getLocalDescription',
    () async => RTCSessionDescription('v=0', 'offer'),
  );

  @override
  Future<void> setRemoteDescription(RTCSessionDescription description) =>
      _call('setRemoteDescription', () async {
        addingTracks = true;
        final streams = noMsid ? <MediaStream>[] : [remote];
        // The first track's event reaches Dart while the signaling thread
        // goes on to the second one.
        onTrack?.call(RTCTrackEvent(streams: streams, track: video));
        await pumpEventQueue();
        await holdAnswer?.future;
        if (kinds.contains(RTCRtpMediaType.RTCRtpMediaTypeAudio)) {
          onTrack?.call(RTCTrackEvent(streams: streams, track: audio));
          await pumpEventQueue();
        }
        addingTracks = false;
        answered = true;
      });

  @override
  Future<List<StatsReport>> getStats([MediaStreamTrack? track]) =>
      _call('getStats', () async {
        stats++;
        await holdStats?.future;
        return [
          StatsReport('V', 'inbound-rtp', 0, {
            'kind': 'video',
            'framesDecoded': 42,
          }),
        ];
      });

  @override
  Future<void> close() async {
    plugin.calls.add('$name close');
    expect(inFlight, 0, reason: 'close while a call is in flight');
    closed++;
  }

  @override
  Future<void> dispose() async {
    plugin.calls.add('$name dispose');
    expect(inFlight, 0, reason: 'dispose while a call is in flight');
    disposed++;
  }
}

class FakeRenderer extends Fake implements RTCVideoRenderer {
  FakeRenderer(this.plugin);
  final FakePlugin plugin;
  final bound = <String?>[];
  bool initialized = false;
  int disposed = 0;
  FakePeer? peer;

  @override
  Function? onFirstFrameRendered;

  @override
  Future<void> initialize() async => initialized = true;

  @override
  Future<void> setSrcObject({MediaStream? stream, String? trackId}) async {
    // Looks the track up through the connection's transceivers.
    if (peer?.addingTracks ?? false) plugin.overlaps++;
    plugin.calls.add('setSrcObject $trackId');
    bound.add(trackId);
  }

  @override
  set srcObject(MediaStream? stream) => plugin.calls.add('srcObject null');

  @override
  Future<void> dispose() async => disposed++;
}

class FakeApi extends WebRtcApi {
  FakeApi(this.plugin);
  final FakePlugin plugin;
  final peers = <FakePeer>[];
  final configurations = <Map<String, dynamic>>[];
  final renderers = <FakeRenderer>[];
  final microphones = <FakeStream>[];
  final ownStreams = <FakeLocalStream>[];

  /// Holds making a stream of our own, when set.
  Completer<void>? holdStream;

  /// The next connection's answer names no stream.
  bool noMsid = false;

  /// What this phone receives, as the plugin lists it (an Android phone
  /// with an HEVC decoder: VP8, VP9, H.264, AV1, H.265, then RTX).
  List<String> receives = const [
    'video/VP8',
    'video/rtx',
    'video/VP9',
    'video/H264',
    'video/AV1',
    'video/H265',
    'video/red',
    'video/ulpfec',
  ];

  /// The capability read fails (an older plugin).
  bool capabilitiesFail = false;
  int capabilityReads = 0;

  @override
  Future<RTCRtpCapabilities> receiverCapabilities(String kind) async {
    capabilityReads++;
    plugin.calls.add('receiverCapabilities $kind');
    if (capabilitiesFail) throw Exception('not implemented');
    return RTCRtpCapabilities(
      codecs: [
        for (final m in receives)
          RTCRtpCodecCapability(clockRate: 90000, mimeType: m),
      ],
    );
  }

  @override
  Future<MediaStream> stream(String label) async {
    await holdStream?.future;
    final s = FakeLocalStream(plugin, label);
    ownStreams.add(s);
    return s;
  }

  @override
  Future<RTCPeerConnection> peer(Map<String, dynamic> configuration) async {
    configurations.add(configuration);
    final p = FakePeer(plugin, 'pc${peers.length + 1}')..noMsid = noMsid;
    noMsid = false;
    peers.add(p);
    renderers.last.peer = p;
    return p;
  }

  @override
  RTCVideoRenderer renderer() {
    final r = FakeRenderer(plugin);
    renderers.add(r);
    return r;
  }

  @override
  Future<void> speaker() async {}

  @override
  Future<MediaStream> microphone(Map<String, dynamic> constraints) async {
    // Names its track after an id no connection uses: lists every
    // connection's transceivers.
    if (plugin.anyAddingTracks) plugin.overlaps++;
    plugin.calls.add('getUserMedia');
    final m = FakeStream('mic${microphones.length + 1}', [
      FakeTrack(plugin, 'mic${microphones.length + 1}-audio', 'audio'),
    ]);
    microphones.add(m);
    return m;
  }
}

/// The demo hub, with an answer that can wait, and the sessions it ended.
class AnswerHub extends FakeHubRepository {
  AnswerHub() : super(clock: testClock, bundle: DiskBundle());

  Completer<void>? holdAnswer;

  /// The relay credentials are still being read (a cold start).
  Completer<List<Map<String, dynamic>>>? holdIce;

  @override
  Future<List<Map<String, dynamic>>> liveIceServers() async =>
      await holdIce?.future ?? await super.liveIceServers();
  int asked = 0;
  final stopped = <String>[];
  final talkStopped = <String>[];

  /// The stream and codec the hub says it serves (null: an older hub).
  String? serves;
  String? codec;
  final offers = <LiveOffer>[];

  @override
  Future<Result<LiveAnswer>> startLive(String cameraId, LiveOffer offer) async {
    asked++;
    offers.add(offer);
    final n = asked;
    await holdAnswer?.future;
    return Ok(
      LiveAnswer(
        sessionId: 'session-$n',
        sdp: 'v=0',
        stream: serves,
        codec: codec,
      ),
    );
  }

  @override
  Future<Result<void>> stopLive(String sessionId) async {
    stopped.add(sessionId);
    return const Ok(null);
  }

  Completer<void>? holdTalk;
  int talkAsked = 0;

  @override
  Future<Result<void>> startTalk(String sessionId) async {
    talkAsked++;
    await holdTalk?.future;
    return const Ok(null);
  }

  @override
  Future<Result<void>> stopTalk(String sessionId) async {
    talkStopped.add(sessionId);
    return const Ok(null);
  }
}

void main() {
  late FakePlugin plugin;
  late FakeApi api;
  late AnswerHub hub;

  test(
    'a computer, with no loudspeaker call in the plugin: Sound on is quiet',
    () async {
      TestWidgetsFlutterBinding.ensureInitialized();
      // No platform side answers here, as on Linux, macOS and Windows.
      await expectLater(const WebRtcApi().speaker(), completes);
    },
  );

  setUp(() {
    plugin = FakePlugin();
    api = FakeApi(plugin);
    hub = AnswerHub();
    WebRtcLiveEngine.forgetDecodes();
  });

  WebRtcConnection connection({String stream = 'sub'}) =>
      WebRtcConnection(hub: hub, cameraId: 'cam-1', stream: stream, api: api);

  /// Started, answered, first frame on screen.
  Future<WebRtcConnection> playing() async {
    final c = connection();
    await c.start();
    await pumpEventQueue();
    (api.renderers.last.onFirstFrameRendered! as void Function())();
    expect(c.phase.value, LivePhase.playing);
    return c;
  }

  test('the offer waits for the saved relay credentials, not for the link: '
      'without them it had no relay candidate (a cold start)', () async {
    const turn = [
      {'urls': 'turn:turn.example', 'username': 'u', 'credential': 'c'},
    ];
    hub.holdIce = Completer();
    final c = connection();
    final started = c.start();
    await pumpEventQueue();
    expect(api.peers, isEmpty);
    hub.holdIce!.complete(turn);
    await started;
    expect(api.configurations.single['iceServers'], turn);
    expect(hub.asked, 1);
    await c.close();
  });

  group('H.265 (ADR 0049)', () {
    test('the offer puts H.265 first, then H.264, through the queue and '
        'before the offer is made', () async {
      final c = connection(stream: 'main');
      await c.start();
      await pumpEventQueue();
      final video = api.peers.single.addedTransceivers.first;
      expect(video.preferred, [
        'video/H265',
        'video/H264',
        'video/VP8',
        'video/rtx',
        'video/VP9',
        'video/AV1',
        'video/red',
        'video/ulpfec',
      ]);
      final calls = plugin.calls;
      expect(
        calls.indexOf('pc1 setCodecPreferences'),
        greaterThan(calls.indexOf('pc1 addTransceiver')),
      );
      expect(
        calls.indexOf('pc1 setCodecPreferences'),
        lessThan(calls.indexOf('pc1 createOffer')),
      );
      expect(plugin.overlaps, 0);
      await c.close();
    });

    test('a phone without H.265 prefers H.264; a failed read keeps the '
        'default offer', () async {
      api.receives = const ['video/VP8', 'video/H264', 'video/rtx'];
      final c = connection();
      await c.start();
      await pumpEventQueue();
      expect(api.peers.single.addedTransceivers.first.preferred, [
        'video/H264',
        'video/VP8',
        'video/rtx',
      ]);
      await c.close();
      api.capabilitiesFail = true;
      final d = connection();
      await d.start();
      await pumpEventQueue();
      expect(api.peers.last.addedTransceivers.first.preferred, isNull);
      expect(hub.asked, 2, reason: 'the live view still starts');
      await d.close();
    });

    test('the stream on screen is the one the hub serves', () async {
      hub
        ..serves = 'sub'
        ..codec = 'h264';
      final c = connection(stream: 'main');
      expect(c.stream, 'main', reason: 'until the hub answers');
      await c.start();
      await pumpEventQueue();
      expect(hub.offers.single.stream, 'main');
      expect((c.stream, c.codec), ('sub', 'h264'));
      await c.close();
      // An older hub says nothing: the asked stream.
      hub
        ..serves = null
        ..codec = null;
      final d = connection(stream: 'main');
      await d.start();
      await pumpEventQueue();
      expect((d.stream, d.codec), ('main', null));
      await d.close();
    });

    test('the engine reads what the phone decodes once', () async {
      final engine = WebRtcLiveEngine(hub, api: api);
      expect(await engine.decodes(), {'h264', 'h265'});
      expect(await engine.decodes(), {'h264', 'h265'});
      expect(api.capabilityReads, 1);
      WebRtcLiveEngine.forgetDecodes();
      api
        ..receives = const ['video/VP8', 'video/H264']
        ..capabilitiesFail = true;
      expect(await engine.decodes(), {'h264'}, reason: 'unknown: H.264');
      api.capabilitiesFail = false;
      expect(await engine.decodes(), {'h264'}, reason: 'read again');
      expect(api.capabilityReads, 3);
      expect(
        preferredVideoCodecs([
          RTCRtpCodecCapability(clockRate: 90000, mimeType: 'video/VP8'),
        ]),
        isEmpty,
        reason: 'nothing the hub sends: no preferences',
      );
    });
  });

  test('the tracks are bound after the answer is set, never while the plugin '
      'adds them', () async {
    final c = connection();
    await c.start();
    await pumpEventQueue();
    final pc = api.peers.single;
    expect(pc.answered, isTrue);
    expect(plugin.overlaps, 0);
    expect(api.renderers.single.bound, ['pc1-video']);
    // Muted by default: the camera's audio track is turned off.
    expect(pc.audio.enabled, isFalse);
    final answerAt = plugin.calls.indexOf('pc1 setRemoteDescription');
    expect(
      plugin.calls.indexOf('setSrcObject pc1-video'),
      greaterThan(answerAt),
    );
    await c.close();
  });

  test('sound on and off waits its turn too', () async {
    final c = await playing();
    c.setMuted(muted: false);
    await pumpEventQueue();
    expect(api.peers.single.audio.enabled, isTrue);
    c.setMuted(muted: true);
    await pumpEventQueue();
    expect(api.peers.single.audio.enabled, isFalse);
    await c.close();
  });

  test('close waits for the stats in flight; later stats never reach the '
      'plugin', () async {
    final c = await playing();
    final pc = api.peers.single..holdStats = Completer();
    final reading = c.stats();
    await pumpEventQueue();
    final closing = c.close();
    expect(c.phase.value, LivePhase.closed);
    await pumpEventQueue();
    expect(pc.closed, 0, reason: 'getStats is still running');
    expect(await c.stats(), isNull);
    expect(await c.relayed(), isFalse);
    pc.holdStats!.complete();
    expect((await reading)?.framesDecoded, 42);
    await closing;
    expect(pc.stats, 1);
    expect(pc.closed, 1);
    expect(pc.disposed, 1);
    expect(api.renderers.single.disposed, 1);
    expect(hub.stopped, ['session-1']);
  });

  test('leaving while the hub answers ends the session it opens, and frees '
      'the connection once', () async {
    hub.holdAnswer = Completer();
    final c = connection();
    final starting = c.start();
    await pumpEventQueue();
    expect(hub.asked, 1);
    await Future.wait([c.close(), c.close()]);
    final pc = api.peers.single;
    expect(pc.closed, 1);
    expect(pc.disposed, 1);
    expect(api.renderers.single.disposed, 1);
    expect(hub.stopped, isEmpty);
    hub.holdAnswer!.complete();
    await starting;
    expect(hub.stopped, ['session-1']);
    expect(pc.answered, isFalse, reason: 'no answer set after close');
    expect(c.phase.value, LivePhase.closed);
  });

  test('leaving while the answer is set: close waits for it, and the tracks '
      'are never bound', () async {
    final c = connection();
    final starting = c.start();
    while (api.peers.isEmpty) {
      await Future<void>.delayed(Duration.zero);
    }
    final peer = api.peers.single..holdAnswer = Completer();
    while (!peer.addingTracks) {
      await Future<void>.delayed(Duration.zero);
    }
    final closing = c.close();
    await pumpEventQueue();
    expect(peer.closed, 0, reason: 'setRemoteDescription is still running');
    peer.holdAnswer!.complete();
    await Future.wait([closing, starting]);
    expect(plugin.overlaps, 0);
    expect(api.renderers.single.bound, isEmpty);
    expect(peer.closed, 1);
    expect(peer.disposed, 1);
    expect(hub.stopped, ['session-1']);
  });

  test("talk's microphone waits for another connection's answer", () async {
    final sd = await playing();
    final hd = connection(stream: 'main');
    final starting = hd.start();
    while (api.peers.length < 2) {
      await Future<void>.delayed(Duration.zero);
    }
    final peer = api.peers.last..holdAnswer = Completer();
    while (!peer.addingTracks) {
      await Future<void>.delayed(Duration.zero);
    }
    final talking = sd.startTalk();
    await pumpEventQueue();
    expect(plugin.calls, isNot(contains('getUserMedia')));
    peer.holdAnswer!.complete();
    await starting;
    expect((await talking).isOk, isTrue);
    expect(sd.talking, isTrue);
    expect(plugin.overlaps, 0);
    expect(api.peers.first.audioSender.tracks, ['mic1-audio']);
    await sd.close();
    expect(api.microphones.single.tracks.single.stopped, isTrue);
    expect(api.microphones.single.disposed, 1);
    expect(hub.talkStopped, ['session-1']);
    await hd.close();
  });

  test('video only (the live grid): no audio transceiver, no audio asked, '
      'no talk', () async {
    final c = WebRtcConnection(
      hub: hub,
      cameraId: 'cam-1',
      stream: 'sub',
      audio: false,
      api: api,
    );
    await c.start();
    await pumpEventQueue();
    final pc = api.peers.single;
    expect(pc.kinds, [RTCRtpMediaType.RTCRtpMediaTypeVideo]);
    expect(
      (pc.offerConstraints!['mandatory'] as Map)['OfferToReceiveAudio'],
      isFalse,
    );
    expect(api.renderers.single.bound, ['pc1-video']);
    expect((await c.startTalk()).isOk, isFalse);
    expect(api.microphones, isEmpty);
    await c.close();
  });

  test('a track the answer named no stream for is added once no other '
      "connection's answer is adding tracks", () async {
    // A: answered; making its own stream for the track waits a moment.
    api
      ..holdStream = Completer()
      ..noMsid = true;
    final a = connection();
    await a.start();
    expect(api.peers.single.answered, isTrue);
    // B (another tile): its answer is adding tracks.
    final b = connection(stream: 'main');
    final bStarting = b.start();
    while (api.peers.length < 2) {
      await Future<void>.delayed(Duration.zero);
    }
    final pb = api.peers.last..holdAnswer = Completer();
    while (!pb.addingTracks) {
      await Future<void>.delayed(Duration.zero);
    }
    api.holdStream!.complete();
    await pumpEventQueue();
    expect(
      api.ownStreams.single.added,
      isEmpty,
      reason: "waits for B's answer",
    );
    pb.holdAnswer!.complete();
    await bStarting;
    await pumpEventQueue();
    expect(plugin.overlaps, 0);
    expect(api.ownStreams.single.added, ['pc1-video']);
    expect(api.renderers.first.bound, ['pc1-video']);
    await a.close();
    await b.close();
  });

  test('a stop before the microphone opens leaves none open', () async {
    final c = await playing();
    final talking = c.startTalk();
    await c.stopTalk();
    expect((await talking).isOk, isTrue);
    expect(c.talking, isFalse);
    expect(api.microphones, isEmpty);
    await c.close();
  });

  test('a stop while the hub opens talk frees the microphone', () async {
    final c = await playing();
    hub.holdTalk = Completer();
    final talking = c.startTalk();
    while (hub.talkAsked == 0) {
      await Future<void>.delayed(Duration.zero);
    }
    await c.stopTalk();
    final mic = api.microphones.single;
    expect(mic.tracks.single.stopped, isTrue);
    expect(mic.disposed, 1);
    hub.holdTalk!.complete();
    expect((await talking).isOk, isTrue);
    expect(c.talking, isFalse);
    expect(api.peers.single.audioSender.tracks, isNot(contains('mic1-audio')));
    expect(hub.talkStopped, contains('session-1'));
    await c.close();
    expect(mic.disposed, 1, reason: 'freed once');
  });
}
