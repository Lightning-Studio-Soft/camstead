import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/platform/pulse_stand_in.dart';
import 'package:flutter_test/flutter_test.dart';

/// A command frame as libpulse sends it: the 20-byte header (length,
/// channel 0xffffffff, offsets, flags), then tag struct values.
Uint8List _command(int command, int tag, [List<int> rest = const []]) {
  final body = [..._u32(command), ..._u32(tag), ...rest];
  final head = ByteData(20)
    ..setUint32(0, body.length)
    ..setUint32(4, 0xffffffff);
  return Uint8List.fromList([...head.buffer.asUint8List(), ...body]);
}

List<int> _u32(int v) => [
  0x4c,
  ...(ByteData(4)..setUint32(0, v)).buffer.asUint8List(),
];

/// libpulse 17's AUTH: protocol 35 with the shm and memfd flags, a cookie.
Uint8List _auth(int tag, {int version = 35}) =>
    _command(PulseStandIn.commandAuth, tag, [
      ..._u32(version | 0x80000000 | 0x40000000),
      0x78, // 'x', the 256-byte cookie
      ...(ByteData(4)..setUint32(0, 256)).buffer.asUint8List(),
      ...List.filled(256, 7),
    ]);

/// The reply's body after its header, checked to be one whole frame.
Uint8List _body(Uint8List frame) {
  final head = ByteData.sublistView(frame, 0, 20);
  expect(head.getUint32(4), 0xffffffff);
  expect(head.getUint32(0), frame.length - 20);
  return Uint8List.sublistView(frame, 20);
}

void main() {
  test('the handshake: its version back, no shared memory, a client index', () {
    final s = PulseStandIn();
    final auth = s.feed(_auth(1));
    expect(_body(auth.single), [
      ..._u32(PulseStandIn.commandReply),
      ..._u32(1),
      ..._u32(35), // neither flag
    ]);
    final name = s.feed(
      _command(PulseStandIn.commandSetClientName, 2, [0x50, 0x4e]), // 'P', 'N'
    );
    expect(_body(name.single), [
      ..._u32(PulseStandIn.commandReply),
      ..._u32(2),
      ..._u32(0),
    ]);
  });

  test('the server info: names, S16LE stereo 48 kHz, a channel map', () {
    final s = PulseStandIn()..feed(_auth(1));
    final info = _body(
      s.feed(_command(PulseStandIn.commandGetServerInfo, 3)).single,
    );
    final text = String.fromCharCodes(info);
    expect(text, contains('16.0\x00'));
    expect(text, contains('${PulseStandIn.sinkName}\x00'));
    // Sample spec: 'a', format 3 (S16LE), 2 channels, 48000 big-endian.
    expect(_contains(info, [0x61, 3, 2, 0x00, 0x00, 0xbb, 0x80]), isTrue);
    // Protocol 15 and later: the channel map ends it ('m', 2, left, right).
    expect(info.sublist(info.length - 4), [0x6d, 2, 1, 2]);
  });

  test('an old client (protocol 14) gets no channel map', () {
    final s = PulseStandIn()..feed(_auth(1, version: 14));
    final info = _body(
      s.feed(_command(PulseStandIn.commandGetServerInfo, 3)).single,
    );
    expect(info.sublist(info.length - 5), _u32(0)); // ends with the cookie
  });

  test('everything else: no such entity, with its tag', () {
    final s = PulseStandIn()..feed(_auth(1));
    // GET_SINK_INFO_LIST (22), CREATE_PLAYBACK_STREAM (3).
    for (final (command, tag) in [(22, 4), (3, 5)]) {
      expect(_body(s.feed(_command(command, tag)).single), [
        ..._u32(PulseStandIn.commandError),
        ..._u32(tag),
        ..._u32(PulseStandIn.errorNoEntity),
      ]);
    }
  });

  test('a frame split across reads, two in one read, audio dropped', () {
    final s = PulseStandIn();
    final auth = _auth(1);
    expect(s.feed(auth.sublist(0, 7)), isEmpty);
    expect(s.feed(auth.sublist(7, 30)), isEmpty);
    expect(s.feed(auth.sublist(30)), hasLength(1));
    // A memory block on channel 0, then two commands at once.
    final audio = (ByteData(20)..setUint32(0, 4)).buffer.asUint8List();
    final replies = s.feed([
      ...audio,
      1,
      2,
      3,
      4,
      ..._command(PulseStandIn.commandGetServerInfo, 2),
      ..._command(22, 3),
    ]);
    expect(replies, hasLength(2));
  });

  test('replies from the client get none', () {
    final s = PulseStandIn();
    expect(s.feed(_command(PulseStandIn.commandReply, 9)), isEmpty);
    expect(s.feed(_command(PulseStandIn.commandError, 9, _u32(1))), isEmpty);
  });

  test('serves on a unix socket from its own isolate', () async {
    final dir = await Directory.systemTemp.createTemp('pulse-stand-in-');
    addTearDown(() => dir.delete(recursive: true));
    final path = '${dir.path}/native';
    final isolate = await PulseStandIn.serve(path);
    addTearDown(isolate.kill);
    final socket = await Socket.connect(
      InternetAddress(path, type: InternetAddressType.unix),
      0,
    );
    addTearDown(socket.destroy);
    final got = <int>[];
    final sub = socket.listen(got.addAll);
    addTearDown(sub.cancel);
    socket.add(_auth(1));
    for (var i = 0; i < 100 && got.length < 35; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }
    expect(_body(Uint8List.fromList(got)), [
      ..._u32(PulseStandIn.commandReply),
      ..._u32(1),
      ..._u32(35),
    ]);
  });

  test('a path it cannot listen on: it says so', () async {
    await expectLater(
      PulseStandIn.serve('/nonexistent-camstead/native'),
      throwsStateError,
    );
  });
}

bool _contains(List<int> haystack, List<int> needle) {
  for (var i = 0; i + needle.length <= haystack.length; i++) {
    var all = true;
    for (var j = 0; j < needle.length; j++) {
      if (haystack[i + j] != needle[j]) {
        all = false;
        break;
      }
    }
    if (all) return true;
  }
  return false;
}
