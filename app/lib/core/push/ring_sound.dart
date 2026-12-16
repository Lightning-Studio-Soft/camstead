import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:equatable/equatable.dart';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:path/path.dart' as p;

/// The sound this phone's doorbell rings play (ADR 0119): a file the person
/// picked, made into 16-bit PCM of at most [maxSeconds] on the phone (iOS:
/// a CAF in `Library/Sounds`, which the notification extension names;
/// Android: a WAV the Doorbell channel made for it plays). None: Default.
class RingSound extends Equatable {
  const RingSound({
    required this.name,
    required this.id,
    required this.path,
    required this.file,
    this.uri,
  });

  /// What the person sees: the picked file's name without its extension.
  final String name;

  /// The first 8 hex digits of the made file's SHA-256.
  final String id;

  /// The made file on this phone.
  final String path;

  /// Its name (`camstead-ring-<id>.caf` or `.wav`): what iOS looks up.
  final String file;

  /// Android: where the notification system reads it (`content://`).
  final String? uri;

  /// Under iOS's 30 s (RingSound.swift, RingPcm.kt).
  static const maxSeconds = 29;

  /// Android: the Doorbell channel this sound rings on. A channel's sound
  /// is fixed once it exists, so each sound has its own.
  String get channel => '${RingAlerts.channel}.$id';

  /// Android's channel can ring with it (it has a `content://` address).
  bool get onAndroid => uri != null;

  Map<String, Object?> toJson() => {
    'name': name,
    'id': id,
    'path': path,
    'file': file,
    'uri': ?uri,
  };

  static RingSound? fromJson(Object? json) {
    if (json is! Map) return null;
    final (name, id, path, file) = (
      json['name'],
      json['id'],
      json['path'],
      json['file'],
    );
    if (name is! String || id is! String || path is! String) return null;
    if (file is! String || !RegExp(r'^[0-9a-f]{8}$').hasMatch(id)) return null;
    final uri = json['uri'];
    return RingSound(
      name: name,
      id: id,
      path: path,
      file: file,
      uri: uri is String ? uri : null,
    );
  }

  @override
  List<Object?> get props => [name, id, path, file, uri];
}

/// The Doorbell channel's id without a sound of its own, and the iOS
/// category (push_delivery.dart re-exports these).
abstract final class RingAlerts {
  static const channel = 'doorbell';

  /// The iOS category the notification extension gives a ring.
  static const category = 'camstead.ring';
  static const answer = 'ring.answer';
  static const dismiss = 'ring.dismiss';

  /// The phone's ringtone: no sound of ours to license, and the person
  /// already knows it means "answer me".
  static const ringtone = 'content://settings/system/ringtone';

  /// The Doorbell channel for [sound] (null: Default, the ringtone).
  static String channelFor(RingSound? sound) =>
      sound != null && sound.onAndroid ? sound.channel : channel;

  /// iOS: Answer opens the app; Dismiss only clears the alert.
  static DarwinNotificationCategory iosCategory({
    required String answer,
    required String dismiss,
  }) => DarwinNotificationCategory(
    category,
    actions: [
      DarwinNotificationAction.plain(
        RingAlerts.answer,
        answer,
        options: {DarwinNotificationActionOption.foreground},
      ),
      DarwinNotificationAction.plain(
        RingAlerts.dismiss,
        dismiss,
        options: {DarwinNotificationActionOption.destructive},
      ),
    ],
  );
}

/// Kept with the push key: background deliveries read it (Android), and the
/// app shares its file name with the iOS extension.
class RingSoundStore {
  RingSoundStore(this.secrets);
  final SecretStore secrets;

  static const key = 'push.ringSound';

  Future<RingSound?> read() async {
    try {
      final raw = await secrets.read(key);
      return raw == null ? null : RingSound.fromJson(jsonDecode(raw));
    } on Object {
      return null;
    }
  }

  Future<void> write(RingSound? sound) => sound == null
      ? secrets.delete(key)
      : secrets.write(key, jsonEncode(sound.toJson()));
}

/// The phone could make no sound of the picked file.
class RingSoundUnsupported implements Exception {
  const RingSoundUnsupported();
}

/// A file made ready by the phone ([RingSoundPlatform.prepare]).
class PreparedRingSound {
  const PreparedRingSound({
    required this.path,
    required this.file,
    required this.id,
    required this.seconds,
    required this.trimmed,
    this.uri,
  });
  final String path;
  final String file;
  final String id;
  final String? uri;
  final double seconds;

  /// It was longer than [RingSound.maxSeconds]: only its start is kept.
  final bool trimmed;
}

/// The phone's side: RingSoundPlugin.swift and MainActivity.kt
/// (`camstead/ring_sound`). Faked in tests.
abstract interface class RingSoundPlatform {
  /// Throws [RingSoundUnsupported] for a file with no sound it can decode.
  Future<PreparedRingSound> prepare(String source);

  /// Plays [path], or the Default sound when null. On this phone only.
  Future<void> play(String? path);
  Future<void> stop();
}

class MethodChannelRingSound implements RingSoundPlatform {
  const MethodChannelRingSound();
  static const _channel = MethodChannel('camstead/ring_sound');

  @override
  Future<PreparedRingSound> prepare(String source) async {
    try {
      final m = await _channel.invokeMapMethod<String, Object?>('prepare', {
        'source': source,
      });
      if (m == null) throw const RingSoundUnsupported();
      return PreparedRingSound(
        path: m['path']! as String,
        file: m['file']! as String,
        id: m['id']! as String,
        uri: m['uri'] as String?,
        seconds: (m['seconds']! as num).toDouble(),
        trimmed: m['trimmed']! as bool,
      );
    } on PlatformException catch (e) {
      if (e.code == 'unsupported') throw const RingSoundUnsupported();
      rethrow;
    }
  }

  @override
  Future<void> play(String? path) =>
      _channel.invokeMethod<void>('play', {'path': path});

  @override
  Future<void> stop() => _channel.invokeMethod<void>('stop');
}

/// A picked file: its name and where the picker left a copy.
typedef PickedSound = ({String name, String path});

/// The system's picker, for sounds. Faked in tests.
abstract interface class SoundFilePicker {
  Future<PickedSound?> pick();
}

class SystemSoundFilePicker implements SoundFilePicker {
  const SystemSoundFilePicker();

  static const _types = [
    XTypeGroup(
      label: 'Sound',
      mimeTypes: ['audio/*'],
      uniformTypeIdentifiers: ['public.audio'],
    ),
  ];

  @override
  Future<PickedSound?> pick() async {
    final file = await openFile(acceptedTypeGroups: _types);
    if (file == null) return null;
    return (name: file.name, path: file.path);
  }
}

/// What choosing a file came to.
enum RingSoundOutcome { chosen, trimmed, unsupported, failed }

/// This phone's ring sound: choosing, Default, and the preview.
class RingSounds {
  RingSounds({
    required this.store,
    this.platform = const MethodChannelRingSound(),
    this.channels,
    this.onChanged,
  });

  final RingSoundStore store;
  final RingSoundPlatform platform;

  /// Android: the Doorbell channels to tidy (null elsewhere). Looked up
  /// when needed: the plugin has no platform side in host tests.
  final AndroidFlutterLocalNotificationsPlugin? Function()? channels;

  /// After a change: iOS rewrites the extension's share.
  final Future<void> Function()? onChanged;

  Future<RingSound?> current() => store.read();

  /// Makes [picked] the ring's sound.
  Future<RingSoundOutcome> choose(PickedSound picked) async {
    final PreparedRingSound ready;
    try {
      ready = await platform.prepare(picked.path);
    } on RingSoundUnsupported {
      return RingSoundOutcome.unsupported;
    } on Object catch (e) {
      Log.w('ring', 'could not make the sound', e);
      return RingSoundOutcome.failed;
    }
    final before = await store.read();
    final name = p.basenameWithoutExtension(picked.name).trim();
    await _set(
      RingSound(
        name: name.isEmpty ? ready.file : name,
        id: ready.id,
        path: ready.path,
        file: ready.file,
        uri: ready.uri,
      ),
    );
    if (before != null && before.path != ready.path) await _delete(before.path);
    return ready.trimmed ? RingSoundOutcome.trimmed : RingSoundOutcome.chosen;
  }

  /// Back to the Default sound.
  Future<void> useDefault() async {
    final before = await store.read();
    await _set(null);
    if (before != null) await _delete(before.path);
  }

  Future<void> _set(RingSound? sound) async {
    await store.write(sound);
    await tidyChannels(sound);
    await onChanged?.call();
  }

  /// Android: only the current sound's Doorbell channel is left (Default's
  /// `doorbell` stays: it's the ringtone, and its own settings are kept).
  Future<void> tidyChannels(RingSound? sound) async {
    try {
      final channels = this.channels?.call();
      if (channels == null) return;
      final keep = RingAlerts.channelFor(sound);
      for (final c
          in await channels.getNotificationChannels() ??
              const <AndroidNotificationChannel>[]) {
        if (c.id.startsWith('${RingAlerts.channel}.') && c.id != keep) {
          await channels.deleteNotificationChannel(channelId: c.id);
        }
      }
    } on Object catch (e) {
      Log.w('ring', 'could not tidy the doorbell channels', e);
    }
  }

  Future<void> preview(RingSound? sound) => platform.play(sound?.path);

  Future<void> stopPreview() => platform.stop();

  Future<void> _delete(String path) async {
    try {
      final f = File(path);
      if (f.existsSync()) await f.delete();
    } on Object {
      // A leftover file is harmless.
    }
  }
}
