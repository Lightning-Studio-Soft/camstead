import 'dart:async';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/pulse_stand_in.dart';
import 'package:ffi/ffi.dart';

/// Whether this computer plays sound. False on a Linux with no sound
/// server (no PulseAudio, no PipeWire's): live view plays video only and
/// says so (docs/qa/2026-12-05-v1-final/linux-audio).
class ComputerSound {
  const ComputerSound({this.available = true});
  final bool available;
}

/// A Linux's sound, checked before anything uses flutter_webrtc.
///
/// libwebrtc stops the process at its first peer connection when no sound
/// server answers, and its prebuilt library can't be given another audio
/// device. So with none, the app serves a stand-in with no speakers
/// ([PulseStandIn]) and points `PULSE_SERVER` at it: live video plays,
/// with no sound. With a server, nothing changes. Checked once a run: a
/// server that comes back is used from the next start.
class LinuxSound {
  LinuxSound({
    required this.reachable,
    required this.startStandIn,
    required this.setEnv,
  });

  /// This machine's: libpulse asks for its server, the stand-in runs in
  /// its own isolate, `setenv` from libc.
  factory LinuxSound.system() => LinuxSound(
    reachable: () => Isolate.run(_pulseAnswers).timeout(
      _probeTimeout + const Duration(seconds: 1),
      onTimeout: () => false,
    ),
    startStandIn: _startStandIn,
    setEnv: _setenv,
  );

  /// Whether a sound server answers, the way libwebrtc looks for one.
  final Future<bool> Function() reachable;

  /// Starts the stand-in; its address for `PULSE_SERVER`.
  final Future<String> Function() startStandIn;
  final void Function(String name, String value) setEnv;

  static const _probeTimeout = Duration(seconds: 2);

  Future<ComputerSound> prepare() async {
    try {
      if (await reachable()) return const ComputerSound();
    } on Object catch (e) {
      Log.w('sound', 'sound check failed', e);
    }
    try {
      setEnv('PULSE_SERVER', await startStandIn());
      Log.i('sound', 'no sound server: live plays video only');
    } on Object catch (e) {
      Log.w('sound', 'no sound server, and no stand-in', e);
    }
    return const ComputerSound(available: false);
  }

  static Future<String> _startStandIn() async {
    // A folder only this user opens (mkdtemp), in the session's runtime
    // folder when there is one.
    final runtime = Platform.environment['XDG_RUNTIME_DIR'];
    final base = runtime != null && Directory(runtime).existsSync()
        ? Directory(runtime)
        : Directory.systemTemp;
    final dir = await base.createTemp('camstead-sound-');
    final path = '${dir.path}/native';
    await PulseStandIn.serve(path);
    return 'unix:$path';
  }

  static void _setenv(String name, String value) {
    final setenv = DynamicLibrary.process()
        .lookupFunction<
          Int32 Function(Pointer<Utf8>, Pointer<Utf8>, Int32),
          int Function(Pointer<Utf8>, Pointer<Utf8>, int)
        >('setenv');
    final n = name.toNativeUtf8();
    final v = value.toNativeUtf8();
    try {
      setenv(n, v, 1);
    } finally {
      malloc
        ..free(n)
        ..free(v);
    }
  }

  /// libpulse's own lookup (`PULSE_SERVER`, its client.conf, the X11
  /// property, then the session's socket), no autospawn: true once a
  /// server is ready. No libpulse at all: false.
  static bool _pulseAnswers() {
    final DynamicLibrary pa;
    try {
      pa = DynamicLibrary.open('libpulse.so.0');
      // No libpulse: dlopen fails with an ArgumentError.
      // ignore: avoid_catching_errors
    } on ArgumentError {
      return false;
    }
    final mainloopNew = pa
        .lookupFunction<Pointer<Void> Function(), Pointer<Void> Function()>(
          'pa_mainloop_new',
        );
    final getApi = pa
        .lookupFunction<
          Pointer<Void> Function(Pointer<Void>),
          Pointer<Void> Function(Pointer<Void>)
        >('pa_mainloop_get_api');
    final contextNew = pa
        .lookupFunction<
          Pointer<Void> Function(Pointer<Void>, Pointer<Utf8>),
          Pointer<Void> Function(Pointer<Void>, Pointer<Utf8>)
        >('pa_context_new');
    final connect = pa
        .lookupFunction<
          Int32 Function(Pointer<Void>, Pointer<Utf8>, Int32, Pointer<Void>),
          int Function(Pointer<Void>, Pointer<Utf8>, int, Pointer<Void>)
        >('pa_context_connect');
    final state = pa
        .lookupFunction<
          Int32 Function(Pointer<Void>),
          int Function(Pointer<Void>)
        >('pa_context_get_state');
    final iterate = pa
        .lookupFunction<
          Int32 Function(Pointer<Void>, Int32, Pointer<Int32>),
          int Function(Pointer<Void>, int, Pointer<Int32>)
        >('pa_mainloop_iterate');
    final disconnect = pa
        .lookupFunction<
          Void Function(Pointer<Void>),
          void Function(Pointer<Void>)
        >('pa_context_disconnect');
    final unref = pa
        .lookupFunction<
          Void Function(Pointer<Void>),
          void Function(Pointer<Void>)
        >('pa_context_unref');
    final free = pa
        .lookupFunction<
          Void Function(Pointer<Void>),
          void Function(Pointer<Void>)
        >('pa_mainloop_free');

    const noAutospawn = 1; // PA_CONTEXT_NOAUTOSPAWN
    // pa_context_state
    const ready = 4;
    const failed = 5;
    const terminated = 6;
    final loop = mainloopNew();
    if (loop == nullptr) return false;
    final name = 'Camstead sound check'.toNativeUtf8();
    final context = contextNew(getApi(loop), name);
    try {
      if (context == nullptr) return false;
      if (connect(context, nullptr, noAutospawn, nullptr) < 0) return false;
      final waited = Stopwatch()..start();
      while (waited.elapsed < _probeTimeout) {
        final s = state(context);
        if (s == ready) return true;
        if (s == failed || s == terminated) return false;
        iterate(loop, 0, nullptr);
        sleep(const Duration(milliseconds: 5));
      }
      return false;
    } finally {
      if (context != nullptr) {
        disconnect(context);
        unref(context);
      }
      free(loop);
      malloc.free(name);
    }
  }
}
