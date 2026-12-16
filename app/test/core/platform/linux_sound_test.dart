import 'dart:io';

import 'package:camstead/core/platform/linux_sound.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  late List<(String, String)> env;
  late int standIns;

  setUp(() {
    env = [];
    standIns = 0;
  });

  LinuxSound sound({
    required Future<bool> Function() reachable,
    Future<bool> Function()? pipeWire,
    Future<String> Function()? startStandIn,
  }) => LinuxSound(
    reachable: reachable,
    pipeWireAnswers: pipeWire ?? () async => true,
    startStandIn:
        startStandIn ??
        () async {
          standIns++;
          return 'unix:/run/user/1000/camstead-sound-x/native';
        },
    setEnv: (n, v) => env.add((n, v)),
  );

  test('a sound server answers: sound, nothing started or changed', () async {
    final s = await sound(reachable: () async => true).prepare();
    expect(s.available, isTrue);
    expect(standIns, 0);
    expect(env, isEmpty);
  });

  test('none: the stand-in starts and PULSE_SERVER points at it', () async {
    final s = await sound(reachable: () async => false).prepare();
    expect(s.available, isFalse);
    expect(standIns, 1);
    expect(env, [
      ('PULSE_SERVER', 'unix:/run/user/1000/camstead-sound-x/native'),
    ]);
  });

  test('a check that fails counts as no server', () async {
    final s = await sound(reachable: () async => throw StateError('no isolate'))
        .prepare();
    expect(s.available, isFalse);
    expect(standIns, 1);
  });

  test('a stand-in that fails: no sound, PULSE_SERVER left alone', () async {
    final s = await sound(
      reachable: () async => false,
      startStandIn: () async => throw StateError('no socket'),
    ).prepare();
    expect(s.available, isFalse);
    expect(env, isEmpty);
  });

  // With no PipeWire server, libmpv's PipeWire output can freeze the app
  // when a clip opens (app/agent-notes/builds-and-release.md "Traps: desktop
  // builds").
  test('no PipeWire server: libpipewire gets no plugins', () async {
    final s = await sound(
      reachable: () async => true,
      pipeWire: () async => false,
    ).prepare();
    expect(s.available, isTrue);
    expect(env, [('SPA_PLUGIN_DIR', LinuxSound.noPipeWire)]);
  });

  test('a PipeWire check that fails counts as no server', () async {
    await sound(
      reachable: () async => true,
      pipeWire: () async => throw StateError('no socket'),
    ).prepare();
    expect(env, [('SPA_PLUGIN_DIR', LinuxSound.noPipeWire)]);
  });

  test('neither server: no plugins, and the stand-in', () async {
    final s = await sound(
      reachable: () async => false,
      pipeWire: () async => false,
    ).prepare();
    expect(s.available, isFalse);
    expect(env, [
      ('SPA_PLUGIN_DIR', LinuxSound.noPipeWire),
      ('PULSE_SERVER', 'unix:/run/user/1000/camstead-sound-x/native'),
    ]);
  });

  test('the system check finds no PipeWire on a missing socket', () async {
    // The real lookup, pointed at a folder with no socket in it.
    final dir = await Directory.systemTemp.createTemp('camstead-pw-');
    addTearDown(() => dir.delete(recursive: true));
    final answers = await LinuxSound.pipeWireAt('${dir.path}/pipewire-0');
    expect(answers, isFalse);
    final server = await ServerSocket.bind(
      InternetAddress('${dir.path}/pipewire-0', type: InternetAddressType.unix),
      0,
    );
    addTearDown(server.close);
    expect(await LinuxSound.pipeWireAt('${dir.path}/pipewire-0'), isTrue);
  });

  test('anywhere else: sound', () {
    expect(const ComputerSound().available, isTrue);
  });
}
