import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/remote/peer_calls.dart';
import 'package:camstead/core/remote/relay.dart';
import 'package:camstead/core/remote/remote_peer.dart';
import 'package:camstead/features/live/data/webrtc_stats.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:clock/clock.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Live video over WebRTC (flutter_webrtc). The hub answers a complete,
/// non-trickle offer with host candidates for its LAN addresses and sends
/// the last GOP at once, so the first frame lands in ~0.3 s.
class WebRtcLiveEngine implements LiveEngine {
  WebRtcLiveEngine(
    this._hub, {
    WebRtcApi api = const WebRtcApi(),
    this.sound = true,
  }) : _api = api;
  final HubRepository _hub;
  final WebRtcApi _api;

  @override
  final bool sound;

  /// Read once a run: the phone's decoders don't change.
  static Future<Set<String>>? _decodes;

  @override
  LiveConnection open({
    required String cameraId,
    required String stream,
    bool audio = true,
  }) {
    final conn = WebRtcConnection(
      hub: _hub,
      cameraId: cameraId,
      stream: stream,
      audio: audio,
      api: _api,
    );
    unawaited(conn._start());
    return conn;
  }

  @override
  Future<Set<String>> decodes() =>
      _decodes ??= _readDecodes(_api).then((codecs) {
        // A failed read isn't kept: the next live view asks again.
        if (codecs == null) _decodes = null;
        return codecs ?? const {'h264'};
      });

  /// Tests: forget what was read.
  @visibleForTesting
  static void forgetDecodes() => _decodes = null;

  static Future<Set<String>?> _readDecodes(WebRtcApi api) async {
    try {
      final caps = await PeerCalls.app.run(
        () => api.receiverCapabilities('video'),
      );
      final codecs = videoCodecNames(caps.codecs ?? const []);
      Log.i('live', 'this phone decodes ${codecs.join(', ')}');
      return codecs;
    } on Object catch (e) {
      Log.w('live', 'video decoders unknown: $e');
      return null;
    }
  }
}

/// The API's codec names (`h264`, `h265`) among a receiver's capabilities
/// (`video/H264`, `video/H265`, …).
Set<String> videoCodecNames(List<RTCRtpCodecCapability> codecs) => {
  for (final c in codecs)
    if (_codecRank(c) == 0) 'h265' else if (_codecRank(c) == 1) 'h264',
};

/// H.265 first, then H.264, then everything else in the order the phone
/// gave (RTX, RED, FEC and the codecs the hub never sends): the offer's
/// preference, so the hub can answer H.265 where the phone decodes it
/// (ADR 0049). Empty when the phone has neither.
List<RTCRtpCodecCapability> preferredVideoCodecs(
  List<RTCRtpCodecCapability> codecs,
) {
  if (!codecs.any((c) => _codecRank(c) < 2)) return const [];
  final ranked = [for (final (i, c) in codecs.indexed) (i, c)]
    ..sort((a, b) {
      final r = _codecRank(a.$2).compareTo(_codecRank(b.$2));
      return r != 0 ? r : a.$1.compareTo(b.$1);
    });
  return [for (final (_, c) in ranked) c];
}

int _codecRank(RTCRtpCodecCapability c) => switch (c.mimeType.toLowerCase()) {
  'video/h265' || 'video/hevc' => 0,
  'video/h264' => 1,
  _ => 2,
};

/// flutter_webrtc's entry points a [WebRtcConnection] uses; tests replace
/// them.
class WebRtcApi {
  const WebRtcApi();

  Future<RTCPeerConnection> peer(Map<String, dynamic> configuration) =>
      createPeerConnection(configuration);

  /// What this phone's WebRTC can receive (its decoders, for video).
  Future<RTCRtpCapabilities> receiverCapabilities(String kind) =>
      getRtpReceiverCapabilities(kind);

  RTCVideoRenderer renderer() => RTCVideoRenderer();

  Future<MediaStream> microphone(Map<String, dynamic> constraints) =>
      navigator.mediaDevices.getUserMedia(constraints);

  /// A stream of our own for a track the answer sent without one.
  Future<MediaStream> stream(String label) => createLocalMediaStream(label);

  /// Camera sound plays on the loudspeaker. Computers have no earpiece to
  /// switch from: flutter_webrtc has no such call there (Linux threw
  /// MissingPluginException on every unmute).
  Future<void> speaker() async {
    try {
      await Helper.setSpeakerphoneOn(true);
    } on MissingPluginException {
      return;
    }
  }
}

/// One live session. Every call into flutter_webrtc goes through [_calls]
/// ([PeerCalls] says why): never two at once, and none after [close].
class WebRtcConnection implements LiveConnection {
  WebRtcConnection({
    required HubRepository hub,
    required this.cameraId,
    required String stream,
    this.audio = true,
    this.firstFrameTimeout = const Duration(seconds: 12),
    WebRtcApi api = const WebRtcApi(),
  }) : _hub = hub,
       _api = api,
       _asked = stream,
       _renderer = api.renderer();

  final HubRepository _hub;
  final WebRtcApi _api;
  final String cameraId;
  final Duration firstFrameTimeout;

  /// False: a video-only offer (the live grid): no audio transceiver, so
  /// no camera sound and no talk.
  final bool audio;

  /// The stream asked for, and the one the hub serves (ADR 0049: another
  /// when this phone can't play the asked one's codec).
  final String _asked;
  String? _served;

  /// The codec the hub answered with (`h264`, `h265`), once it did.
  String? get codec => _codec;
  String? _codec;

  @override
  String get stream => _served ?? _asked;

  final LiveNotifier _phase = LiveNotifier(LivePhase.connecting);
  final RTCVideoRenderer _renderer;
  final _calls = PeerCalls();
  RTCPeerConnection? _pc;
  MediaStream? _remote;
  MediaStreamTrack? _audioTrack;
  bool _muted = true;
  RTCRtpSender? _audioSender;
  MediaStream? _microphone;
  Timer? _talkHeartbeat;
  int _talkGeneration = 0;
  bool _talking = false;
  bool _renewing = false;
  String? _sessionId;
  Timer? _timeout;
  var _rendererReady = false;
  AppFailure? _failure;

  bool get _closed => _calls.closed;

  @override
  ValueListenable<LivePhase> get phase => _phase;

  @override
  AppFailure? get failure => _failure;

  void _fail(AppFailure f) {
    if (_closed || _phase.value == LivePhase.failed) return;
    Log.w('live', 'session failed: $f');
    _failure = f;
    _phase.value = LivePhase.failed;
  }

  /// Tests: [WebRtcLiveEngine.open] starts it.
  @visibleForTesting
  Future<void> start() => _start();

  Future<void> _start() async {
    final took = clock.stopwatch()..start();
    try {
      // Read once: the link can change while the offer is gathered, and an
      // offer waits only for what its own servers can give.
      final asking = _hub.liveIceServers()..ignore();
      await _calls.run(() async {
        await _renderer.initialize();
        _rendererReady = true;
      });
      _renderer.onFirstFrameRendered = () {
        _timeout?.cancel();
        if (!_closed) _phase.value = LivePhase.playing;
      };
      final iceServers = await asking;
      final pc = await _calls.run(
        () async => _pc = await _api.peer({
          'iceServers': iceServers,
          'sdpSemantics': 'unified-plan',
          'bundlePolicy': 'max-bundle',
        }),
      );
      pc
        ..onTrack = _onTrack
        ..onIceConnectionState = ((s) => Log.d('live', 'ice $s'))
        ..onConnectionState = (s) {
          Log.d('live', 'connection $s');
          if (s == RTCPeerConnectionState.RTCPeerConnectionStateFailed) {
            _fail(const AppFailure(FailureKind.offline, code: 'ice_failed'));
          }
          if (s == RTCPeerConnectionState.RTCPeerConnectionStateFailed ||
              s == RTCPeerConnectionState.RTCPeerConnectionStateDisconnected) {
            unawaited(stopTalk());
          }
        };
      final video = await _calls.run(
        () => pc.addTransceiver(
          kind: RTCRtpMediaType.RTCRtpMediaTypeVideo,
          init: RTCRtpTransceiverInit(direction: TransceiverDirection.RecvOnly),
        ),
      );
      await _preferCodecs(video);
      if (audio) {
        final transceiver = await _calls.run(
          () => pc.addTransceiver(
            kind: RTCRtpMediaType.RTCRtpMediaTypeAudio,
            init: RTCRtpTransceiverInit(
              direction: TransceiverDirection.SendRecv,
            ),
          ),
        );
        _audioSender = transceiver.sender;
      }
      // Receive camera audio without opening this phone's microphone.
      final offer = await _calls.run(
        () => pc.createOffer({
          'mandatory': {
            'OfferToReceiveAudio': audio,
            'OfferToReceiveVideo': true,
          },
          'optional': <Object>[],
        }),
      );
      await _calls.run(() => pc.setLocalDescription(offer));
      await gatherIce(
        pc,
        Duration(seconds: iceServers.isEmpty ? 2 : 4),
        iceServers: iceServers,
        localDescription: () => _calls.run(pc.getLocalDescription),
      );
      final local = await _calls.run(pc.getLocalDescription);
      final offerMs = took.elapsedMilliseconds;
      final r = await _hub.startLive(
        cameraId,
        LiveOffer(stream: stream, sdp: local?.sdp ?? offer.sdp ?? ''),
      );
      switch (r) {
        case Err(:final failure):
          _fail(failure);
        case Ok(:final value):
          if (_closed) {
            // Closed while the hub answered: the teardown had no session
            // to end yet.
            unawaited(_hub.stopLive(value.sessionId));
            return;
          }
          _sessionId = value.sessionId;
          _served = value.stream;
          _codec = value.codec;
          Log.i(
            'live',
            'answer for $_asked in ${took.elapsedMilliseconds} ms '
                '(offer $offerMs), serving $stream '
                '(${value.codec ?? 'h264'})',
          );
          Log.d('live', 'session ${value.sessionId}');
          // The plugin adds the received tracks while this runs; what
          // _onTrack does with them waits in the queue until it's done.
          await _calls.run(
            () => PeerCalls.app.run(
              () => pc.setRemoteDescription(
                RTCSessionDescription(value.sdp, 'answer'),
              ),
            ),
          );
          if (_closed) return;
          _timeout = Timer(
            firstFrameTimeout,
            () =>
                _fail(const AppFailure(FailureKind.offline, code: 'no_video')),
          );
      }
    } on PeerClosed {
      // Closed while connecting: the teardown freed what was made.
    } on Object catch (e) {
      _fail(AppFailure(FailureKind.unknown, message: '$e'));
    }
  }

  /// H.265 first where this phone decodes it, then H.264 (ADR 0049): the
  /// hub answers with the stream's own codec when the offer has it, else
  /// another of the camera's streams. Without preferences the offer is
  /// the phone's default, which the hub reads the same way.
  Future<void> _preferCodecs(RTCRtpTransceiver video) async {
    try {
      await _calls.run(() async {
        final caps = await _api.receiverCapabilities('video');
        final ordered = preferredVideoCodecs(caps.codecs ?? const []);
        if (ordered.isNotEmpty) await video.setCodecPreferences(ordered);
      });
    } on PeerClosed {
      rethrow;
    } on Object catch (e) {
      Log.d('live', 'codec preferences: $e');
    }
  }

  /// Arrives while setRemoteDescription runs; the track is bound after it.
  void _onTrack(RTCTrackEvent e) => _calls.fire('track', () => _bind(e));

  Future<void> _bind(RTCTrackEvent e) async {
    if (e.track.kind == 'audio') {
      _audioTrack = e.track;
      e.track.enabled = !_muted;
      return;
    }
    if (e.track.kind != 'video') return;
    var stream = e.streams.firstOrNull;
    if (stream == null) {
      // The answer had no msid: wrap the track in a stream of our own.
      // Adding it looks the track up in every connection's transceivers
      // (`getTrackForId` without a connection), so it waits for any other
      // connection's answer, like getUserMedia (the live grid has several).
      final own = await _api.stream('camstead-$cameraId');
      await PeerCalls.app.run(() => own.addTrack(e.track));
      stream = own;
    }
    _remote = stream;
    // Unified Plan can replace a stream wrapper when its audio track arrives.
    // Resolve the received video track explicitly, so an HD swap never binds
    // an empty/stale stream while its decoder is already receiving frames.
    try {
      await _renderer.setSrcObject(stream: stream, trackId: e.track.id);
    } on Object {
      _fail(const AppFailure(FailureKind.unknown, code: 'video_renderer'));
    }
  }

  @override
  void setMuted({required bool muted}) {
    _muted = muted;
    if (_audioTrack != null) {
      _calls.fire('mute', () async => _audioTrack?.enabled = !_muted);
    }
    if (!muted) unawaited(_api.speaker());
  }

  @override
  bool get talking => _talking;

  @override
  Future<Result<void>> startTalk() async {
    final session = _sessionId;
    final sender = _audioSender;
    if (_closed || session == null || sender == null) {
      return const Err(AppFailure(FailureKind.offline));
    }
    if (_talking) return const Ok(null);
    final generation = ++_talkGeneration;
    MediaStreamTrack? track;
    try {
      track = await _calls.run(() async {
        if (generation != _talkGeneration) return null;
        await _releaseMicrophone();
        final microphone = await PeerCalls.app.run(
          () => _api.microphone({
            'audio': {
              'echoCancellation': true,
              'noiseSuppression': true,
              'autoGainControl': true,
            },
            'video': false,
          }),
        );
        // Held at once, so a stop or the teardown queued behind this call
        // frees it.
        _microphone = microphone;
        return microphone.getAudioTracks().firstOrNull?..enabled = false;
      });
    } on PeerClosed {
      return const Ok(null);
    } on Object {
      return const Err(
        AppFailure(FailureKind.forbidden, code: 'microphone_denied'),
      );
    }
    if (_closed || generation != _talkGeneration) return const Ok(null);
    final voice = track;
    if (voice == null) {
      await stopTalk();
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'microphone_unavailable'),
      );
    }
    final opened = await _hub.startTalk(session);
    if (_closed || generation != _talkGeneration) {
      if (_microphone == null && !_talking) unawaited(_hub.stopTalk(session));
      return const Ok(null);
    }
    if (!opened.isOk) {
      await stopTalk();
      return opened;
    }
    try {
      await _calls.run(() async {
        await sender.replaceTrack(voice);
        if (generation == _talkGeneration) voice.enabled = true;
      });
      if (_closed || generation != _talkGeneration) return const Ok(null);
      _talking = true;
      _phase.changed();
      _talkHeartbeat = Timer.periodic(const Duration(milliseconds: 500), (
        _,
      ) async {
        if (_renewing || !_talking || generation != _talkGeneration) return;
        _renewing = true;
        try {
          final result = await _hub
              .keepTalkAlive(session)
              .timeout(const Duration(milliseconds: 1400));
          if (!result.isOk && generation == _talkGeneration) await stopTalk();
        } on Object {
          if (generation == _talkGeneration) await stopTalk();
        } finally {
          if (generation == _talkGeneration) _renewing = false;
        }
      });
      return const Ok(null);
    } on PeerClosed {
      return const Ok(null);
    } on Object {
      if (generation != _talkGeneration) return const Ok(null);
      await stopTalk();
      return const Err(
        AppFailure(FailureKind.offline, code: 'talk_unavailable'),
      );
    }
  }

  @override
  Future<void> stopTalk() async {
    _talkGeneration++;
    _talkHeartbeat?.cancel();
    _talkHeartbeat = null;
    _renewing = false;
    final wasTalking = _talking;
    _talking = false;
    var released = false;
    try {
      released = await _calls.run(_releaseMicrophone);
    } on PeerClosed {
      // The teardown releases it.
    }
    if (wasTalking && !_closed) _phase.changed();
    final session = _sessionId;
    if (session != null && (wasTalking || released)) {
      unawaited(_hub.stopTalk(session));
    }
  }

  /// Stops and frees the microphone, if one is open; true when it was.
  /// Runs inside a call (or the teardown).
  Future<bool> _releaseMicrophone() async {
    final microphone = _microphone;
    _microphone = null;
    if (microphone == null) return false;
    for (final track in microphone.getTracks()) {
      try {
        await track.stop();
      } on Object {
        /* Already ended by the OS/peer. */
      }
    }
    try {
      await _audioSender?.replaceTrack(null);
    } on Object {
      /* Peer already closed. */
    }
    try {
      await microphone.dispose();
    } on Object {
      /* Already disposed. */
    }
    return true;
  }

  Future<List<StatsReport>?> _stats() async {
    final pc = _pc;
    if (pc == null) return null;
    try {
      return await _calls.run(pc.getStats);
    } on Object {
      return null;
    }
  }

  @override
  Future<bool> relayed() async {
    final reports = await _stats();
    return reports != null && selectedPairIsRelayed(reports);
  }

  @override
  Future<LiveStats?> stats() async {
    final reports = await _stats();
    if (reports == null) return null;
    return liveStatsFrom(reports.map((r) => (r.id, r.type, r.values)));
  }

  /// Native QA diagnostics without addresses or captured audio content.
  Future<int> receivedAudioPackets() async {
    var packets = 0;
    for (final s in await _stats() ?? const <StatsReport>[]) {
      if (s.type == 'inbound-rtp' &&
          (s.values['kind'] == 'audio' || s.values['mediaType'] == 'audio')) {
        packets += (s.values['packetsReceived'] as num? ?? 0).toInt();
      }
    }
    return packets;
  }

  @override
  Widget buildView(BuildContext context, {BoxFit fit = BoxFit.contain}) =>
      RTCVideoView(
        _renderer,
        objectFit: fit == BoxFit.cover
            ? RTCVideoViewObjectFit.RTCVideoViewObjectFitCover
            : RTCVideoViewObjectFit.RTCVideoViewObjectFitContain,
      );

  /// Waits for the call in flight, skips the rest, then frees everything
  /// once (also when called again).
  @override
  Future<void> close() {
    final first = !_closed;
    final done = _calls.close(_teardown);
    if (first) {
      _talkGeneration++;
      _talkHeartbeat?.cancel();
      _phase.value = LivePhase.closed;
    }
    return done;
  }

  Future<void> _teardown() async {
    _timeout?.cancel();
    _talkHeartbeat?.cancel();
    _talkHeartbeat = null;
    final wasTalking = _talking;
    _talking = false;
    final hadMicrophone = await _releaseMicrophone();
    final id = _sessionId;
    _sessionId = null;
    if (id != null) {
      if (wasTalking || hadMicrophone) unawaited(_hub.stopTalk(id));
      unawaited(_hub.stopLive(id));
    }
    final pc = _pc;
    _pc = null;
    try {
      await pc?.close();
    } on Object catch (e) {
      Log.d('live', 'close: $e');
    }
    _audioTrack = null;
    if (_rendererReady) {
      _rendererReady = false;
      try {
        _renderer.srcObject = null;
        await _renderer.dispose();
      } on Object catch (e) {
        Log.d('live', 'renderer: $e');
      }
    }
    try {
      await _remote?.dispose();
    } on Object catch (e) {
      Log.d('live', 'stream: $e');
    }
    _remote = null;
    // Last: the renderer and the stream let go of its track first.
    try {
      await pc?.dispose();
    } on Object catch (e) {
      Log.d('live', 'dispose: $e');
    }
  }
}
