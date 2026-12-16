import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:flutter_test/flutter_test.dart';

import 'hub_fixtures_test.dart' show normalize;

/// contracts/fixtures/media (2026-10-17): the camera's card, its sounds,
/// the picture and video settings and the recording stopped by a new
/// picture round-trip unchanged; `camstead-core` asserts the same files
/// from Rust.
final Map<String, Json Function(Json)> mediaRoundTrips = {
  'Camera': (j) => Camera.fromJson(j).toJson(),
  'CameraCard': (j) => CameraCard.fromJson(j).toJson(),
  'CardPatch': (j) => CardPatch.fromJson(j).toJson(),
  'FormatRequest': (j) => FormatRequest.fromJson(j).toJson(),
  'CameraSounds': (j) => CameraSounds.fromJson(j).toJson(),
  'SoundsPatch': (j) => SoundsPatch.fromJson(j).toJson(),
  'WsMessage': (j) => WsMessage.fromJson(j).toJson(),
  'CameraSettings': (j) => CameraSettings.fromJson(j).toJson(),
  'SettingPatch': (j) => SettingPatch.fromJson(j).toJson(),
};

Json _read(String name) => asJson(
  jsonDecode(File('../contracts/fixtures/media/$name').readAsStringSync()),
);

void main() {
  final manifest = _read('manifest.json');

  test('every media fixture is listed and has a Dart model', () {
    final files = Directory('../contracts/fixtures/media')
        .listSync()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'manifest.json');
    expect(files.where((f) => !manifest.containsKey(f)), isEmpty);
    expect(
      manifest.values.where((t) => !mediaRoundTrips.containsKey(t)),
      isEmpty,
    );
  });

  for (final MapEntry(key: file, value: type as String) in manifest.entries) {
    test('$file ($type) round-trips', () {
      final json = _read(file);
      expect(normalize(mediaRoundTrips[type]!(json)), normalize(json));
    });
  }

  test('a camera says it has a card and sounds; older ones say nothing', () {
    final c = Camera.fromJson(_read('camera_media.json'));
    expect(c.capabilities.card, isTrue);
    expect(c.capabilities.sounds, isTrue);
    const none = CameraCapabilities();
    expect(none.toJson().containsKey('card'), isFalse);
    expect(none.toJson().containsKey('sounds'), isFalse);
  });

  test('the card: ready, a new one, none; its space in MiB', () {
    final ready = CameraCard.fromJson(_read('camera_card.json'));
    expect(ready.state, CardState.ready);
    expect(ready.usedMib, 488095 - 304570);
    expect(ready.usedShare, closeTo(0.376, 0.001));
    expect(ready.overwrite, isTrue);
    expect(ready.streams, [StreamKind.main, StreamKind.sub]);
    final fresh = CameraCard.fromJson(_read('camera_card_unformatted.json'));
    expect(fresh.state, CardState.unformatted);
    final none = CameraCard.fromJson(_read('camera_card_none.json'));
    expect(none.state, CardState.none);
    expect(
      (none.capacityMib, none.freeMib, none.usedShare),
      (null, null, null),
    );
    final patch = CardPatch.fromJson(_read('card_patch.json'));
    expect(patch.revision, ready.revision);
    expect(ready.applied(patch).overwrite, isFalse);
    expect(
      FormatRequest.fromJson(_read('format_request.json')).revision,
      ready.revision,
    );
    // A state from a newer hub: in, not usable.
    expect(CardState.fromWire('future'), CardState.unmounted);
  });

  test('sounds: volumes, tunes and chimes; a patch names only changes', () {
    final s = CameraSounds.fromJson(_read('camera_sounds.json'));
    expect(s.volumes.map((v) => v.kind), [
      VolumeKind.speaker,
      VolumeKind.talk,
      VolumeKind.doorbell,
      VolumeKind.alarm,
      VolumeKind.message,
    ]);
    expect(s.doorbellButton, isTrue);
    expect(s.chime(3)!.tunes[1], const ChimeTune(kind: 'motion', tune: null));
    final kitchen = s.chime(5)!;
    expect(kitchen.online, isFalse);
    expect((kitchen.volume, kitchen.led), (null, null));
    expect(kitchen.tunes, isEmpty);
    final patch = SoundsPatch.fromJson(_read('sounds_patch.json'));
    // A chime's silent kind is sent as null, not left out.
    final hall = asJsonList(patch.toJson()['chimes']).single;
    expect(asJsonList(hall['tunes']).last, {'kind': 'visitor', 'tune': null});
    final next = s.applied(patch);
    expect(next.volumeOf(VolumeKind.speaker)!.level.value, 55);
    expect(next.volumeOf(VolumeKind.doorbell)!.level.value, 70);
    expect(next.doorbellButton, isFalse);
    expect(next.tunes.last, const EventTune(event: 'visitor', tune: 'goodday'));
    expect(next.chime(3)!.volume!.value, 2);
    expect(next.chime(3)!.tunes.map((t) => t.tune), [
      null,
      'loop',
      'moonlight',
    ]);
    expect(next.chime(5), kitchen);
    final speaker = CameraSounds.fromJson(_read('camera_sounds_speaker.json'));
    expect(speaker.volumes.single.kind, VolumeKind.speaker);
    expect(speaker.doorbellButton, isNull);
    expect(speaker.tunes, isEmpty);
    expect(speaker.chimes, isEmpty);
  });

  test('a new picture stops a manual recording, and says so', () {
    final m = WsMessage.fromJson(_read('ws_recording_stream_changed.json'));
    expect(
      RecordingStopReason.fromWire((m as WsRecordingStopped).reason),
      RecordingStopReason.streamChanged,
    );
  });

  test('the display section, and a resolution change', () {
    final d = CameraSettings.fromJson(_read('camera_settings_display.json'));
    expect(d.fields.first.id, 'hdResolution');
    expect(d.fields.first.options, contains('2560*1440'));
    final p = SettingPatch.fromJson(_read('setting_patch_resolution.json'));
    expect(d.fields.first.accepts(p.value), isTrue);
    expect(p.expected, d.fields.first.value);
  });
}
