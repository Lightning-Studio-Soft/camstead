import 'package:camstead/core/errors/result.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

enum LivePhase {
  connecting,

  /// The first frame is on screen.
  playing,
  failed,
  closed,
}

/// Phase notifications also announce changes to the connection's talk state.
class LiveNotifier extends ValueNotifier<LivePhase> {
  LiveNotifier(super._value);
  void changed() => notifyListeners();
}

/// What the phone's video receiver counted since the session started
/// (WebRTC `inbound-rtp`, cumulative): the stall watchdog and QA read it.
class LiveStats {
  const LiveStats({
    required this.framesDecoded,
    this.framesReceived = 0,
    this.framesDropped = 0,
    this.freezes = 0,
    this.freezeSeconds = 0,
    this.packetsReceived = 0,
    this.packetsLost = 0,
    this.nacks = 0,
    this.plis = 0,
    this.bytesReceived = 0,
    this.jitterBufferSeconds = 0,
    this.jitterBufferEmitted = 0,
    this.fps,
    this.width,
    this.height,
    this.rttMs,
    this.codec,
    this.decoder,
  });

  final int framesDecoded;
  final int framesReceived;
  final int framesDropped;
  final int freezes;
  final double freezeSeconds;
  final int packetsReceived;
  final int packetsLost;
  final int nacks;
  final int plis;
  final int bytesReceived;

  /// Total time frames waited in the jitter buffer, and how many left it.
  final double jitterBufferSeconds;
  final int jitterBufferEmitted;
  final double? fps;
  final int? width;
  final int? height;

  /// The selected ICE pair's current round trip.
  final double? rttMs;

  /// The video's codec (`h264`, `h265`) and the decoder the phone uses
  /// for it (WebRTC's `decoderImplementation`, e.g. a MediaCodec name or
  /// `VideoToolbox`), when the stats say (ADR 0049).
  final String? codec;
  final String? decoder;

  Map<String, Object?> toJson() => {
    'codec': codec,
    'decoder': decoder,
    'framesDecoded': framesDecoded,
    'framesReceived': framesReceived,
    'framesDropped': framesDropped,
    'freezes': freezes,
    'freezeSeconds': freezeSeconds,
    'packetsReceived': packetsReceived,
    'packetsLost': packetsLost,
    'nacks': nacks,
    'plis': plis,
    'bytesReceived': bytesReceived,
    'jitterBufferSeconds': jitterBufferSeconds,
    'jitterBufferEmitted': jitterBufferEmitted,
    'fps': fps,
    'width': width,
    'height': height,
    'rttMs': rttMs,
  };
}

/// One live video session with the hub (contracts/hub-api.md → Live video).
abstract class LiveConnection {
  /// `sub` or `main`: the stream on screen. The hub can serve another
  /// than the one asked for, when the phone can't play its codec (an
  /// H.265 main from a phone without H.265 gets the H.264 sub, ADR 0049).
  String get stream;

  ValueListenable<LivePhase> get phase;

  /// Why [phase] is [LivePhase.failed].
  AppFailure? get failure;

  /// Controls remote playout only; never changes the camera's microphone.
  void setMuted({required bool muted});
  bool get talking;
  Future<Result<void>> startTalk();
  Future<void> stopTalk();

  /// The video, sized by its parent.
  Widget buildView(BuildContext context, {BoxFit fit = BoxFit.contain});

  /// Whether the video comes through a TURN relay (counted against the
  /// home's relay allowance on Camstead cloud).
  Future<bool> relayed() async => false;

  /// The receiver's counters, when the engine has any (WebRTC).
  Future<LiveStats?> stats() async => null;

  /// Ends the session (`DELETE /v1/live/{id}`) and frees the decoder.
  Future<void> close();
}

/// Opens live sessions: WebRTC with a real hub, bundled pictures in demo
/// mode and tests.
abstract interface class LiveEngine {
  /// Starts connecting at once; watch [LiveConnection.phase]. Without
  /// [audio] the offer asks for video only (the live grid, ADR 0047): no
  /// camera sound, no talk, one track fewer to set up.
  LiveConnection open({
    required String cameraId,
    required String stream,
    bool audio = true,
  });

  /// The video codecs this phone plays live, as the API names them
  /// (`h264`, `h265`; ADR 0049). HD follows it: an H.265 main stream is
  /// offered only where the phone decodes H.265.
  Future<Set<String>> decodes();

  /// Whether this device plays sound: false on a Linux with no sound
  /// server (`ComputerSound`). Then live view asks for video only, offers
  /// no Sound or Talk, and says so.
  bool get sound;
}
