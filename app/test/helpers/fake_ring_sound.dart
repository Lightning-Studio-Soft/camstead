import 'dart:io';

import 'package:camstead/core/push/ring_sound.dart';

/// The phone's side of the ring sound, in memory: [prepare] writes a small
/// file in [dir] (or refuses, as told) and records what plays.
class FakeRingSoundPlatform implements RingSoundPlatform {
  FakeRingSoundPlatform(this.dir);

  final Directory dir;

  /// How the next [prepare] answers.
  Exception? refuse;
  bool trimmed = false;
  String id = '0a1b2c3d';
  String? uri;
  final played = <String?>[];
  int stops = 0;

  @override
  Future<PreparedRingSound> prepare(String source) async {
    if (refuse case final e?) throw e;
    final file = 'camstead-ring-$id.caf';
    final path = '${dir.path}/$file';
    File(path).writeAsBytesSync([1, 2, 3]);
    return PreparedRingSound(
      path: path,
      file: file,
      id: id,
      uri: uri,
      seconds: trimmed ? 29 : 3,
      trimmed: trimmed,
    );
  }

  @override
  Future<void> play(String? path) async => played.add(path);

  @override
  Future<void> stop() async => stops++;
}

/// Answers [file] (null: the person closed the picker).
class FakeSoundFilePicker implements SoundFilePicker {
  FakeSoundFilePicker([this.file]);
  PickedSound? file;
  Exception? error;
  int picks = 0;

  @override
  Future<PickedSound?> pick() async {
    picks++;
    if (error case final e?) throw e;
    return file;
  }
}
