import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The hub's free local AI (ADR 0113; `contracts/hub-api.md` "Local AI"):
/// what an event's picture shows, the AI page's status and switches, and
/// search.

/// What the hub's AI found in an event's picture (`Event.ai`).
class EventAi extends Equatable {
  const EventAi({
    this.byHub = false,
    this.labels = const [],
    this.boxes = const [],
    this.caption,
  });

  factory EventAi.fromJson(Json j) => EventAi(
    byHub: j['byHub'] as bool? ?? false,
    labels: [for (final l in (j['labels'] as List?) ?? const []) l as String],
    boxes: [
      for (final b in (j['boxes'] as List?) ?? const [])
        ZonePosition.fromJson(asJson(b)),
    ],
    caption: j['caption'] as String?,
  );

  /// The hub, not the camera, raised the event.
  final bool byHub;

  /// The most specific words ("dog", "truck"), most sure first.
  final List<String> labels;
  final List<ZonePosition> boxes;

  /// One line about the picture.
  final String? caption;

  Json toJson() => {
    if (byHub) 'byHub': true,
    'labels': labels,
    'boxes': [for (final b in boxes) b.toJson()],
    'caption': ?caption,
  };

  @override
  List<Object?> get props => [byHub, labels, boxes, caption];
}

/// The AI's tasks, each turned on by itself.
abstract final class AiTaskName {
  static const detection = 'detection';
  static const search = 'search';
  static const captions = 'captions';
}

/// What the hub's machine affords (`AiStatus.tier`).
abstract final class AiTier {
  static const off = 'off';
  static const phone = 'phone';
  static const small = 'small';
  static const desktop = 'desktop';
}

/// A task's model on the hub (`AiTaskStatus.state`).
abstract final class AiModelState {
  static const absent = 'absent';
  static const downloading = 'downloading';
  static const ready = 'ready';
  static const failed = 'failed';
}

class AiModel extends Equatable {
  const AiModel({
    required this.id,
    required this.title,
    required this.licence,
    required this.size,
  });

  factory AiModel.fromJson(Json j) => AiModel(
    id: j['id'] as String,
    title: j['title'] as String,
    licence: j['licence'] as String,
    size: asInt(j['size']),
  );

  final String id;
  final String title;
  final String licence;

  /// Bytes to download.
  final int size;

  Json toJson() => {'id': id, 'title': title, 'licence': licence, 'size': size};

  @override
  List<Object?> get props => [id, title, licence, size];
}

class AiTaskStatus extends Equatable {
  const AiTaskStatus({
    required this.task,
    required this.on,
    required this.allowed,
    required this.state,
    this.model,
    this.downloaded = 0,
    this.error,
  });

  factory AiTaskStatus.fromJson(Json j) => AiTaskStatus(
    task: j['task'] as String,
    on: j['on'] as bool? ?? false,
    allowed: j['allowed'] as bool? ?? false,
    model: j['model'] == null ? null : AiModel.fromJson(asJson(j['model'])),
    state: j['state'] as String? ?? AiModelState.absent,
    downloaded: asInt(j['downloaded']),
    error: j['error'] as String?,
  );

  final String task;
  final bool on;

  /// The hub's tier runs it.
  final bool allowed;
  final AiModel? model;
  final String state;
  final int downloaded;
  final String? error;

  bool get ready => state == AiModelState.ready;

  /// 0–1 of the model downloaded.
  double get progress {
    final size = model?.size ?? 0;
    return size <= 0 ? 0 : (downloaded / size).clamp(0, 1).toDouble();
  }

  AiTaskStatus copyWith({bool? on, String? state, int? downloaded}) =>
      AiTaskStatus(
        task: task,
        on: on ?? this.on,
        allowed: allowed,
        model: model,
        state: state ?? this.state,
        downloaded: downloaded ?? this.downloaded,
        error: error,
      );

  Json toJson() => {
    'task': task,
    'on': on,
    'allowed': allowed,
    'model': model?.toJson(),
    'state': state,
    'downloaded': downloaded,
    'error': ?error,
  };

  @override
  List<Object?> get props => [
    task,
    on,
    allowed,
    model,
    state,
    downloaded,
    error,
  ];
}

class AiMachine extends Equatable {
  const AiMachine({
    required this.cores,
    required this.memoryMib,
    required this.arch,
    required this.os,
  });

  factory AiMachine.fromJson(Json j) => AiMachine(
    cores: asInt(j['cores']),
    memoryMib: asInt(j['memoryMib']),
    arch: j['arch'] as String? ?? '',
    os: j['os'] as String? ?? '',
  );

  final int cores;
  final int memoryMib;
  final String arch;
  final String os;

  Json toJson() => {
    'cores': cores,
    'memoryMib': memoryMib,
    'arch': arch,
    'os': os,
  };

  @override
  List<Object?> get props => [cores, memoryMib, arch, os];
}

class AiQueue extends Equatable {
  const AiQueue({
    this.waiting = 0,
    this.dropped = 0,
    this.analysed = 0,
    this.lastMs,
  });

  factory AiQueue.fromJson(Json j) => AiQueue(
    waiting: asInt(j['waiting']),
    dropped: asInt(j['dropped']),
    analysed: asInt(j['analysed']),
    lastMs: (j['lastMs'] as num?)?.toInt(),
  );

  final int waiting;
  final int dropped;
  final int analysed;
  final int? lastMs;

  Json toJson() => {
    'waiting': waiting,
    'dropped': dropped,
    'analysed': analysed,
    'lastMs': lastMs,
  };

  @override
  List<Object?> get props => [waiting, dropped, analysed, lastMs];
}

/// `GET /v1/ai`.
class AiStatus extends Equatable {
  const AiStatus({
    required this.tier,
    required this.tierReason,
    required this.machine,
    required this.tasks,
    this.queue = const AiQueue(),
  });

  factory AiStatus.fromJson(Json j) => AiStatus(
    tier: j['tier'] as String? ?? AiTier.off,
    tierReason: j['tierReason'] as String? ?? '',
    machine: AiMachine.fromJson(asJson(j['machine'])),
    tasks: [
      for (final t in (j['tasks'] as List?) ?? const [])
        AiTaskStatus.fromJson(asJson(t)),
    ],
    queue: j['queue'] == null
        ? const AiQueue()
        : AiQueue.fromJson(asJson(j['queue'])),
  );

  final String tier;
  final String tierReason;
  final AiMachine machine;
  final List<AiTaskStatus> tasks;
  final AiQueue queue;

  AiTaskStatus? task(String name) =>
      tasks.where((t) => t.task == name).firstOrNull;

  /// A model is on its way: the page asks again.
  bool get downloading =>
      tasks.any((t) => t.on && t.state == AiModelState.downloading);

  AiStatus copyWith({List<AiTaskStatus>? tasks}) => AiStatus(
    tier: tier,
    tierReason: tierReason,
    machine: machine,
    tasks: tasks ?? this.tasks,
    queue: queue,
  );

  Json toJson() => {
    'tier': tier,
    'tierReason': tierReason,
    'machine': machine.toJson(),
    'tasks': [for (final t in tasks) t.toJson()],
    'queue': queue.toJson(),
  };

  @override
  List<Object?> get props => [tier, tierReason, machine, tasks, queue];
}

/// `PUT /v1/ai`: the tasks to switch; one left out stays.
class AiPatch extends Equatable {
  const AiPatch({this.detection, this.search, this.captions});

  factory AiPatch.fromJson(Json j) => AiPatch(
    detection: j['detection'] as bool?,
    search: j['search'] as bool?,
    captions: j['captions'] as bool?,
  );

  /// One task on or off.
  factory AiPatch.task(String task, {required bool on}) => switch (task) {
    AiTaskName.detection => AiPatch(detection: on),
    AiTaskName.search => AiPatch(search: on),
    _ => AiPatch(captions: on),
  };

  final bool? detection;
  final bool? search;
  final bool? captions;

  bool? of(String task) => switch (task) {
    AiTaskName.detection => detection,
    AiTaskName.search => search,
    AiTaskName.captions => captions,
    _ => null,
  };

  Json toJson() => {
    'detection': ?detection,
    'search': ?search,
    'captions': ?captions,
  };

  @override
  List<Object?> get props => [detection, search, captions];
}

/// How a search ranked its events (`EventSearch.by`).
abstract final class SearchBy {
  static const pictures = 'pictures';
  static const words = 'words';
}

class SearchHit extends Equatable {
  const SearchHit({required this.event, required this.score});

  factory SearchHit.fromJson(Json j) => SearchHit(
    event: HubEvent.fromJson(asJson(j['event'])),
    score: (j['score'] as num?)?.toDouble() ?? 0,
  );

  final HubEvent event;
  final double score;

  Json toJson() => {'event': event.toJson(), 'score': score};

  @override
  List<Object?> get props => [event, score];
}

/// `GET /v1/events/search`.
class EventSearch extends Equatable {
  const EventSearch({required this.by, required this.results});

  factory EventSearch.fromJson(Json j) => EventSearch(
    by: j['by'] as String? ?? SearchBy.words,
    results: [
      for (final r in (j['results'] as List?) ?? const [])
        SearchHit.fromJson(asJson(r)),
    ],
  );

  final String by;
  final List<SearchHit> results;

  Json toJson() => {
    'by': by,
    'results': [for (final r in results) r.toJson()],
  };

  @override
  List<Object?> get props => [by, results];
}

/// The detection kind of each word the hub's AI uses (`camstead_ai`'s
/// COCO classes).
const aiLabelKinds = <String, String>{
  'person': 'person',
  'bicycle': 'vehicle',
  'car': 'vehicle',
  'motorcycle': 'vehicle',
  'bus': 'vehicle',
  'truck': 'vehicle',
  'bird': 'pet',
  'cat': 'pet',
  'dog': 'pet',
  'horse': 'pet',
  'sheep': 'pet',
  'cow': 'pet',
  'bear': 'pet',
};

extension EventAiLabel on EventAi {
  /// The most sure word for what an event of [kind] saw ("dog" for a pet),
  /// or null when the AI saw nothing of that kind.
  String? labelFor(String kind) =>
      labels.where((l) => aiLabelKinds[l] == kind).firstOrNull;
}

/// `GET/PUT /v1/cameras/{id}/ai`: whether the hub's AI looks at this camera
/// (2026-12-05; ADR 0113). On until turned off.
/// `GET/PUT /v1/ai/cloud` (2026-12-10): the owner's yes to Cloud AI on the
/// hub itself. Off until turned on; the hub sends no picture to Cloud AI
/// without it, whatever the cloud says. An older hub answers 404.
class CloudAiSwitch extends Equatable {
  const CloudAiSwitch({required this.on});

  factory CloudAiSwitch.fromJson(Json j) =>
      CloudAiSwitch(on: j['on'] as bool? ?? false);

  final bool on;

  Json toJson() => {'on': on};

  @override
  List<Object?> get props => [on];
}

/// `describe` of a camera's AI settings (ADR 0123 §2).
enum AiDescribe {
  everything,

  /// Rings, people, pets, packages, crying and vehicles.
  vehicles,

  /// The same without vehicles.
  people;

  static AiDescribe? parse(Object? v) =>
      values.where((d) => d.name == v).firstOrNull;
}

class CameraAi extends Equatable {
  const CameraAi({required this.on, this.describe});

  factory CameraAi.fromJson(Json j) => CameraAi(
    on: j['on'] as bool? ?? true,
    describe: AiDescribe.parse(j['describe']),
  );

  final bool on;

  /// Which events Cloud AI describes (ADR 0123). Null from a hub without
  /// the choice, or with one this app doesn't know: it isn't shown.
  final AiDescribe? describe;

  Json toJson() => {'on': on, 'describe': ?describe?.name};

  @override
  List<Object?> get props => [on, describe];
}
