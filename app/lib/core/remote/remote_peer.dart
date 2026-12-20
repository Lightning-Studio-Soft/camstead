import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:clock/clock.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Testable boundary around native WebRTC. No camera or microphone access.
abstract interface class RemotePeer {
  Future<String> offer();
  Future<void> answer(String sdp);
  Future<void> get ready;
  Stream<String> get frames;
  Future<void> send(String frame);
  Future<void> close();
}

/// Waits for a complete, non-trickle offer, with a bounded wait. iOS rarely
/// calls gathering complete before [timeout] (2026-10-10: every remote live
/// start waited the full 4 s), so it also stops once the offer has what the
/// session needs: a relay candidate when [iceServers] has a TURN server,
/// else a server-reflexive one when it has STUN, else a host one. What may
/// still come after it gets [settle] more ([settleFor]).
/// [localDescription] reads the offer as it grows (through the connection's
/// call queue when it has one); the connection's own `getLocalDescription`
/// by default.
Future<void> gatherIce(
  RTCPeerConnection pc,
  Duration timeout, {
  List<Map<String, dynamic>> iceServers = const [],
  Duration settle = const Duration(milliseconds: 300),
  Future<RTCSessionDescription?> Function()? localDescription,
}) async {
  final read = localDescription ?? pc.getLocalDescription;
  final needed = neededCandidate(iceServers);
  final waited = clock.stopwatch()..start();
  Duration? enoughAt;
  while (waited.elapsed < timeout) {
    if (pc.iceGatheringState ==
        RTCIceGatheringState.RTCIceGatheringStateComplete) {
      return;
    }
    final sdp = (await read())?.sdp ?? '';
    if (hasCandidate(sdp, needed)) {
      final since = enoughAt ??= waited.elapsed;
      if (waited.elapsed - since >= settleFor(sdp, needed, settle)) return;
    }
    await Future<void>.delayed(const Duration(milliseconds: 50));
  }
}

/// How long an offer with its [needed] candidate waits for others: not at
/// all with both a relay and a server-reflexive one (the fallback and the
/// direct path are there); a third of [settle] when STUN is all there is to
/// ask; else [settle] (a relay that came before STUN's answer; the other
/// addresses of a phone at home).
Duration settleFor(String sdp, String needed, Duration settle) =>
    switch (needed) {
      'relay' => hasCandidate(sdp, 'srflx') ? Duration.zero : settle,
      'srflx' => settle ~/ 3,
      _ => settle,
    };

/// The candidate type a session with these ICE servers waits for.
String neededCandidate(List<Map<String, dynamic>> iceServers) {
  bool any(String scheme) => iceServers.any((s) {
    final urls = s['urls'];
    final list = urls is List ? urls : [urls];
    return list.any((u) => '$u'.startsWith(scheme));
  });
  if (any('turn')) return 'relay';
  if (any('stun')) return 'srflx';
  return 'host';
}

/// Whether [sdp] has an ICE candidate of [type] (`host`, `srflx`, `relay`).
bool hasCandidate(String sdp, String type) =>
    RegExp('^a=candidate:.* typ $type( |\$)', multiLine: true).hasMatch(sdp);

class WebRtcRemotePeer implements RemotePeer {
  WebRtcRemotePeer(this.iceServers) {
    // A failed native channel can precede the session awaiting ready.
    unawaited(_ready.future.then<void>((_) {}, onError: (Object _) {}));
  }
  final List<Map<String, dynamic>> iceServers;
  final _frames = StreamController<String>.broadcast();
  final _ready = Completer<void>();
  RTCPeerConnection? _pc;
  RTCDataChannel? _channel;
  bool _closed = false;

  @override
  Future<void> get ready => _ready.future;
  @override
  Stream<String> get frames => _frames.stream;

  /// Connection diagnostics for native QA. Callers must not log addresses.
  Future<List<StatsReport>> stats() async {
    final pc = _pc;
    return pc == null ? [] : await pc.getStats();
  }

  @override
  Future<String> offer() async {
    final pc = await createPeerConnection({
      'iceServers': iceServers,
      'sdpSemantics': 'unified-plan',
      'bundlePolicy': 'max-bundle',
    });
    if (_closed) {
      await pc.close();
      await pc.dispose();
      throw const AppFailure(FailureKind.offline);
    }
    _pc = pc;
    pc.onConnectionState = (state) {
      if (state == RTCPeerConnectionState.RTCPeerConnectionStateFailed ||
          state == RTCPeerConnectionState.RTCPeerConnectionStateClosed ||
          state == RTCPeerConnectionState.RTCPeerConnectionStateDisconnected) {
        unawaited(close());
      }
    };
    final channel = await pc.createDataChannel('api', RTCDataChannelInit());
    if (_closed) {
      await channel.close();
      throw const AppFailure(FailureKind.offline);
    }
    _channel = channel;
    channel
      ..onMessage = (message) {
        if (!_closed && !message.isBinary) _frames.add(message.text);
      }
      ..onDataChannelState = (state) {
        if (state == RTCDataChannelState.RTCDataChannelOpen &&
            !_ready.isCompleted) {
          _ready.complete();
        } else if (state == RTCDataChannelState.RTCDataChannelClosed) {
          unawaited(close());
        }
      };
    final offer = await pc.createOffer({});
    await pc.setLocalDescription(offer);
    await gatherIce(pc, const Duration(seconds: 4), iceServers: iceServers);
    return (await pc.getLocalDescription())?.sdp ?? offer.sdp ?? '';
  }

  @override
  Future<void> answer(String sdp) async {
    if (_closed || _pc == null) throw const AppFailure(FailureKind.offline);
    await _pc!.setRemoteDescription(RTCSessionDescription(sdp, 'answer'));
  }

  @override
  Future<void> send(String frame) async {
    if (_closed || _channel?.state != RTCDataChannelState.RTCDataChannelOpen) {
      throw const AppFailure(FailureKind.offline);
    }
    await _channel!.send(RTCDataChannelMessage(frame));
  }

  @override
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    if (!_ready.isCompleted) {
      _ready.completeError(const AppFailure(FailureKind.offline));
    }
    unawaited(_frames.close());
    final channel = _channel;
    final pc = _pc;
    _channel = null;
    _pc = null;
    try {
      await channel?.close();
    } finally {
      try {
        await pc?.close();
      } finally {
        await pc?.dispose();
      }
    }
  }
}
