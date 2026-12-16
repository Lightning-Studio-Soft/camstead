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
    Future<String> Function()? startStandIn,
  }) => LinuxSound(
    reachable: reachable,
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

  test('anywhere else: sound', () {
    expect(const ComputerSound().available, isTrue);
  });
}
