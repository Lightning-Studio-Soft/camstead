import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The camera's card and its sounds (contracts/hub-api.md, "The camera's
/// card" and "Sounds", 2026-10-17). What the camera hasn't got is absent
/// (null or empty). Nothing here plays a sound.

// ------------------------------------------------------------- the card

/// Whether a card is in and usable.
enum CardState {
  /// It records.
  ready,

  /// New, or from another device: nothing is recorded until it's formatted.
  unformatted,

  /// In, but the camera can't use it.
  unmounted,

  /// No card.
  none;

  /// A state this app doesn't know reads as [unmounted] (in, not usable).
  static CardState fromWire(Object? v) =>
      values.where((s) => s.name == v).firstOrNull ?? unmounted;
}

/// `GET /v1/cameras/{id}/card`.
class CameraCard extends Equatable {
  const CameraCard({
    required this.revision,
    required this.state,
    this.capacityMib,
    this.freeMib,
    this.overwrite,
    this.streams = const [],
  });

  factory CameraCard.fromJson(Json j) => CameraCard(
    revision: j['revision'] as String,
    state: CardState.fromWire(j['state']),
    capacityMib: (j['capacityMib'] as num?)?.toInt(),
    freeMib: (j['freeMib'] as num?)?.toInt(),
    overwrite: j['overwrite'] as bool?,
    streams: asStrings(j['streams']).map(StreamKind.fromWire).toList(),
  );

  /// Names the card and its settings, not its free space.
  final String revision;
  final CardState state;

  /// MiB; null with no card.
  final int? capacityMib;
  final int? freeMib;

  /// When full: delete the oldest (true) or stop (false); null when the
  /// camera has no such setting.
  final bool? overwrite;

  /// What it records to the card.
  final List<StreamKind> streams;

  int? get usedMib => switch ((capacityMib, freeMib)) {
    (final c?, final f?) => (c - f).clamp(0, c),
    _ => null,
  };

  /// The share in use, 0–1.
  double? get usedShare {
    final c = capacityMib;
    final u = usedMib;
    if (c == null || u == null || c <= 0) return null;
    return (u / c).clamp(0.0, 1.0);
  }

  CameraCard applied(CardPatch p) => CameraCard(
    revision: revision,
    state: state,
    capacityMib: capacityMib,
    freeMib: freeMib,
    overwrite: p.overwrite ?? overwrite,
    streams: streams,
  );

  Json toJson() => {
    'revision': revision,
    'state': state.name,
    if (capacityMib != null) 'capacityMib': capacityMib,
    if (freeMib != null) 'freeMib': freeMib,
    if (overwrite != null) 'overwrite': overwrite,
    'streams': streams.map((s) => s.name).toList(),
  };

  @override
  List<Object?> get props => [
    revision,
    state,
    capacityMib,
    freeMib,
    overwrite,
    streams,
  ];
}

/// `PUT /v1/cameras/{id}/card`: what's left out stays.
class CardPatch extends Equatable {
  const CardPatch({required this.revision, this.overwrite});

  factory CardPatch.fromJson(Json j) => CardPatch(
    revision: j['revision'] as String,
    overwrite: j['overwrite'] as bool?,
  );

  final String revision;
  final bool? overwrite;

  Json toJson() => {
    'revision': revision,
    if (overwrite != null) 'overwrite': overwrite,
  };

  @override
  List<Object?> get props => [revision, overwrite];
}

/// `POST /v1/cameras/{id}/card/format`: the card the owner saw. Every
/// recording on it is erased.
class FormatRequest extends Equatable {
  const FormatRequest({required this.revision});

  factory FormatRequest.fromJson(Json j) =>
      FormatRequest(revision: j['revision'] as String);

  final String revision;

  Json toJson() => {'revision': revision};

  @override
  List<Object?> get props => [revision];
}

// ------------------------------------------------------------- sounds

/// `volumes[].kind`.
abstract final class VolumeKind {
  /// The camera's speaker: siren, talk and other sounds.
  static const speaker = 'speaker';

  /// The voice from the app and quick replies.
  static const talk = 'talk';

  /// A doorbell's own sound.
  static const doorbell = 'doorbell';

  /// A Home Hub's or NVR's alarm.
  static const alarm = 'alarm';

  /// A Home Hub's or NVR's spoken prompts.
  static const message = 'message';
}

/// The tunes a Home Hub or NVR plays: [alarm] (the siren's sound) and the
/// melodies, in the camera app's order.
abstract final class Tunes {
  static const alarm = 'alarm';
  static const melodies = [
    'citybird',
    'originaltune',
    'pianokey',
    'loop',
    'attraction',
    'hophop',
    'goodday',
    'operetta',
    'moonlight',
    'waybackhome',
  ];

  /// What a Home Hub's event can play.
  static const List<String> forEvents = [alarm, ...melodies];
}

/// One of the camera's volumes, with its range.
class SoundVolume extends Equatable {
  const SoundVolume({required this.kind, required this.level});

  factory SoundVolume.fromJson(Json j) =>
      SoundVolume(kind: j['kind'] as String, level: DetectionLevel.fromJson(j));

  /// [VolumeKind].
  final String kind;
  final DetectionLevel level;

  SoundVolume withValue(int v) =>
      SoundVolume(kind: kind, level: level.withValue(v));

  Json toJson() => {'kind': kind, ...level.toJson()};

  @override
  List<Object?> get props => [kind, level];
}

/// What a Home Hub plays for one of the camera's events (`alarm`,
/// `visitor`).
class EventTune extends Equatable {
  const EventTune({required this.event, required this.tune});

  factory EventTune.fromJson(Json j) =>
      EventTune(event: j['event'] as String, tune: j['tune'] as String);

  final String event;

  /// [Tunes.forEvents].
  final String tune;

  Json toJson() => {'event': event, 'tune': tune};

  @override
  List<Object?> get props => [event, tune];
}

/// What a chime plays for one detection kind; null: silent for it.
class ChimeTune extends Equatable {
  const ChimeTune({required this.kind, required this.tune});

  factory ChimeTune.fromJson(Json j) =>
      ChimeTune(kind: j['kind'] as String, tune: j['tune'] as String?);

  final String kind;

  /// [Tunes.melodies], never `alarm`; null: off.
  final String? tune;

  Json toJson() => {'kind': kind, 'tune': tune};

  @override
  List<Object?> get props => [kind, tune];
}

/// A Reolink chime paired with the doorbell. Offline: shown, not changed.
class Chime extends Equatable {
  const Chime({
    required this.id,
    required this.name,
    required this.online,
    this.volume,
    this.led,
    this.tunes = const [],
  });

  factory Chime.fromJson(Json j) => Chime(
    id: asInt(j['id']),
    name: j['name'] as String,
    online: j['online'] as bool? ?? false,
    volume: j['volume'] == null
        ? null
        : DetectionLevel.fromJson(asJson(j['volume'])),
    led: j['led'] as bool?,
    tunes: asJsonList(j['tunes']).map(ChimeTune.fromJson).toList(),
  );

  final int id;
  final String name;
  final bool online;
  final DetectionLevel? volume;
  final bool? led;
  final List<ChimeTune> tunes;

  Chime applied(ChimePatch p) => Chime(
    id: id,
    name: name,
    online: online,
    volume: switch ((volume, p.volume)) {
      (final v?, final n?) => v.withValue(n),
      (final v, _) => v,
    },
    led: p.led ?? led,
    tunes: [
      for (final t in tunes)
        p.tunes?.where((x) => x.kind == t.kind).firstOrNull ?? t,
    ],
  );

  Json toJson() => {
    'id': id,
    'name': name,
    'online': online,
    if (volume case final v?) 'volume': v.toJson(),
    if (led != null) 'led': led,
    if (tunes.isNotEmpty) 'tunes': tunes.map((t) => t.toJson()).toList(),
  };

  @override
  List<Object?> get props => [id, name, online, volume, led, tunes];
}

/// `GET /v1/cameras/{id}/sounds`.
class CameraSounds extends Equatable {
  const CameraSounds({
    required this.revision,
    this.volumes = const [],
    this.doorbellButton,
    this.tunes = const [],
    this.chimes = const [],
  });

  factory CameraSounds.fromJson(Json j) => CameraSounds(
    revision: j['revision'] as String,
    volumes: asJsonList(j['volumes']).map(SoundVolume.fromJson).toList(),
    doorbellButton: j['doorbellButton'] as bool?,
    tunes: asJsonList(j['tunes']).map(EventTune.fromJson).toList(),
    chimes: asJsonList(j['chimes']).map(Chime.fromJson).toList(),
  );

  final String revision;
  final List<SoundVolume> volumes;

  /// The doorbell plays its own sound when pressed; null: no such setting.
  final bool? doorbellButton;

  /// What a Home Hub or NVR plays for this camera.
  final List<EventTune> tunes;
  final List<Chime> chimes;

  bool get isEmpty =>
      volumes.isEmpty &&
      doorbellButton == null &&
      tunes.isEmpty &&
      chimes.isEmpty;

  SoundVolume? volumeOf(String kind) =>
      volumes.where((v) => v.kind == kind).firstOrNull;

  Chime? chime(int id) => chimes.where((c) => c.id == id).firstOrNull;

  /// As it will be once [p] is written.
  CameraSounds applied(SoundsPatch p) => CameraSounds(
    revision: revision,
    volumes: [
      for (final v in volumes)
        if (p.volumes?[v.kind] case final n?) v.withValue(n) else v,
    ],
    doorbellButton: p.doorbellButton ?? doorbellButton,
    tunes: [
      for (final t in tunes)
        p.tunes?.where((x) => x.event == t.event).firstOrNull ?? t,
    ],
    chimes: [
      for (final c in chimes)
        if (p.chimes?.where((x) => x.id == c.id).firstOrNull case final x?)
          c.applied(x)
        else
          c,
    ],
  );

  Json toJson() => {
    'revision': revision,
    if (volumes.isNotEmpty) 'volumes': volumes.map((v) => v.toJson()).toList(),
    if (doorbellButton != null) 'doorbellButton': doorbellButton,
    if (tunes.isNotEmpty) 'tunes': tunes.map((t) => t.toJson()).toList(),
    if (chimes.isNotEmpty) 'chimes': chimes.map((c) => c.toJson()).toList(),
  };

  @override
  List<Object?> get props => [revision, volumes, doorbellButton, tunes, chimes];
}

/// One chime's changes in a [SoundsPatch].
class ChimePatch extends Equatable {
  const ChimePatch({required this.id, this.volume, this.led, this.tunes});

  factory ChimePatch.fromJson(Json j) => ChimePatch(
    id: asInt(j['id']),
    volume: (j['volume'] as num?)?.toInt(),
    led: j['led'] as bool?,
    tunes: j['tunes'] == null
        ? null
        : asJsonList(j['tunes']).map(ChimeTune.fromJson).toList(),
  );

  final int id;
  final int? volume;
  final bool? led;

  /// Only the kinds that change.
  final List<ChimeTune>? tunes;

  Json toJson() => {
    'id': id,
    if (volume != null) 'volume': volume,
    if (led != null) 'led': led,
    if (tunes case final t?) 'tunes': t.map((x) => x.toJson()).toList(),
  };

  @override
  List<Object?> get props => [id, volume, led, tunes];
}

/// `PUT /v1/cameras/{id}/sounds`: only what changes.
class SoundsPatch extends Equatable {
  const SoundsPatch({
    required this.revision,
    this.volumes,
    this.doorbellButton,
    this.tunes,
    this.chimes,
  });

  factory SoundsPatch.fromJson(Json j) => SoundsPatch(
    revision: j['revision'] as String,
    volumes: j['volumes'] == null
        ? null
        : {
            for (final e in asJson(j['volumes']).entries)
              e.key: (e.value as num).toInt(),
          },
    doorbellButton: j['doorbellButton'] as bool?,
    tunes: j['tunes'] == null
        ? null
        : asJsonList(j['tunes']).map(EventTune.fromJson).toList(),
    chimes: j['chimes'] == null
        ? null
        : asJsonList(j['chimes']).map(ChimePatch.fromJson).toList(),
  );

  final String revision;

  /// Kind → level, only those that change.
  final Map<String, int>? volumes;
  final bool? doorbellButton;
  final List<EventTune>? tunes;
  final List<ChimePatch>? chimes;

  Json toJson() => {
    'revision': revision,
    'volumes': ?volumes,
    if (doorbellButton != null) 'doorbellButton': doorbellButton,
    if (tunes case final t?) 'tunes': t.map((x) => x.toJson()).toList(),
    if (chimes case final c?) 'chimes': c.map((x) => x.toJson()).toList(),
  };

  @override
  List<Object?> get props => [revision, volumes, doorbellButton, tunes, chimes];
}
