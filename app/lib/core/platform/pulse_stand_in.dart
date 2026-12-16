import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

/// A stand-in PulseAudio server with no speakers and no microphones, for a
/// Linux with no sound server (`linux_sound.dart`).
///
/// flutter_webrtc's libwebrtc opens PulseAudio when the first peer
/// connection is made, and with no server it stops the whole process
/// (`adm_helpers.cc` "Failed to initialize the ADM"). Its prebuilt library
/// can't be given another audio device, so this answers what that check
/// needs: the handshake (AUTH, SET_CLIENT_NAME) and the server's info. Every
/// other request gets "no such entity": libwebrtc finds no speaker, logs it
/// and plays no sound, and live video works.
///
/// The native protocol (PulseAudio's `pstream.c`, `tagstruct.c`,
/// `context.c`, `introspect.c`): frames of a 20-byte header (length,
/// channel, two offsets, flags, big-endian) then a tag struct of typed
/// values; channel 0xffffffff carries commands.
class PulseStandIn {
  static const _control = 0xffffffff;
  static const _versionMask = 0x0000ffff;
  static const commandError = 0;
  static const commandReply = 2;
  static const commandAuth = 8;
  static const commandSetClientName = 9;
  static const commandGetServerInfo = 20;

  /// `PA_ERR_NOENTITY`.
  static const errorNoEntity = 5;

  /// The name libwebrtc and anything else connecting reads.
  static const sinkName = 'camstead.no-sound';

  var _pending = Uint8List(0);
  var _version = 0;

  /// The client's bytes in, the replies out (none until a whole frame is
  /// in). A frame that isn't a command is dropped.
  List<Uint8List> feed(List<int> bytes) {
    _pending = Uint8List.fromList([..._pending, ...bytes]);
    final replies = <Uint8List>[];
    while (_pending.length >= 20) {
      final head = ByteData.sublistView(_pending, 0, 20);
      final length = head.getUint32(0);
      if (_pending.length < 20 + length) break;
      final channel = head.getUint32(4);
      final body = Uint8List.sublistView(_pending, 20, 20 + length);
      _pending = Uint8List.fromList(_pending.sublist(20 + length));
      if (channel != _control) continue;
      final reply = _answer(_TagReader(body));
      if (reply != null) replies.add(_frame(reply));
    }
    return replies;
  }

  Uint8List? _answer(_TagReader r) {
    final command = r.u32();
    final tag = r.u32();
    if (command == null || tag == null) return null;
    // Replies and errors from the client (none are asked for) need none.
    if (command == commandReply || command == commandError) return null;
    switch (command) {
      case commandAuth:
        final version = r.u32();
        if (version == null) return _error(tag);
        // The client's own version back, with neither shared memory flag:
        // everything goes over the socket.
        _version = version & _versionMask;
        return (_TagWriter()
              ..u32(commandReply)
              ..u32(tag)
              ..u32(_version))
            .bytes;
      case commandSetClientName:
        final w = _TagWriter()
          ..u32(commandReply)
          ..u32(tag);
        if (_version >= 13) w.u32(0); // the client's index
        return w.bytes;
      case commandGetServerInfo:
        final w = _TagWriter()
          ..u32(commandReply)
          ..u32(tag)
          ..string('Camstead no-sound stand-in')
          ..string('16.0')
          ..string('camstead')
          ..string('localhost')
          // S16LE, stereo, 48 kHz.
          ..sampleSpec(format: 3, channels: 2, rate: 48000)
          ..string(sinkName)
          ..string(sinkName)
          ..u32(0); // cookie
        if (_version >= 15) w.channelMap(const [1, 2]); // front left, right
        return w.bytes;
      default:
        return _error(tag);
    }
  }

  Uint8List _error(int tag) =>
      (_TagWriter()
            ..u32(commandError)
            ..u32(tag)
            ..u32(errorNoEntity))
          .bytes;

  static Uint8List _frame(Uint8List body) {
    final head = ByteData(20)
      ..setUint32(0, body.length)
      ..setUint32(4, _control);
    return Uint8List.fromList([...head.buffer.asUint8List(), ...body]);
  }

  /// Serves the stand-in on a unix socket at [path] from its own isolate:
  /// flutter_webrtc blocks the platform thread, which may be this
  /// isolate's, while libwebrtc connects. Returns once it listens; throws
  /// when it can't.
  static Future<Isolate> serve(String path) async {
    final ready = ReceivePort();
    final isolate = await Isolate.spawn(_serve, (
      path,
      ready.sendPort,
    ), debugName: 'pulse-stand-in');
    final first = await ready.first;
    ready.close();
    if (first is String) {
      isolate.kill();
      throw StateError(first);
    }
    return isolate;
  }

  static Future<void> _serve((String, SendPort) args) async {
    final (path, ready) = args;
    final ServerSocket server;
    try {
      server = await ServerSocket.bind(
        InternetAddress(path, type: InternetAddressType.unix),
        0,
      );
    } on Object catch (e) {
      ready.send('$e');
      return;
    }
    ready.send(null);
    await for (final socket in server) {
      final protocol = PulseStandIn();
      socket.listen(
        (data) => protocol.feed(data).forEach(socket.add),
        onError: (Object _) => socket.destroy(),
        onDone: socket.destroy,
        cancelOnError: true,
      );
    }
  }
}

/// PulseAudio's tag struct, the few types the stand-in reads.
class _TagReader {
  _TagReader(this._bytes) : _data = ByteData.sublistView(_bytes);
  final Uint8List _bytes;
  final ByteData _data;
  var _at = 0;

  int? u32() {
    if (_at + 5 > _bytes.length || _bytes[_at] != 0x4c) return null; // 'L'
    final v = _data.getUint32(_at + 1);
    _at += 5;
    return v;
  }
}

/// PulseAudio's tag struct, the few types the stand-in writes.
class _TagWriter {
  final _b = BytesBuilder();

  Uint8List get bytes => _b.toBytes();

  void u32(int v) {
    _b
      ..addByte(0x4c) // 'L'
      ..add((ByteData(4)..setUint32(0, v)).buffer.asUint8List());
  }

  void string(String s) {
    _b
      ..addByte(0x74) // 't'
      ..add(s.codeUnits)
      ..addByte(0);
  }

  void sampleSpec({
    required int format,
    required int channels,
    required int rate,
  }) {
    _b
      ..addByte(0x61) // 'a'
      ..addByte(format)
      ..addByte(channels)
      ..add((ByteData(4)..setUint32(0, rate)).buffer.asUint8List());
  }

  void channelMap(List<int> positions) {
    _b
      ..addByte(0x6d) // 'm'
      ..addByte(positions.length);
    positions.forEach(_b.addByte);
  }
}
