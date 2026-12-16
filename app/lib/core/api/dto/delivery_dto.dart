import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/week_hours.dart';
import 'package:equatable/equatable.dart';

export 'package:camstead/core/api/dto/week_hours.dart';

/// Email alerts and FTP uploads (contracts/hub-api.md, "Email alerts and
/// FTP uploads"): the camera's own, and the hub's own mail. Passwords are
/// write-only: replies say only whether one is set (`hasPassword`); a
/// camera may also show its logins and addresses masked (`ca**ra@…`), so
/// a field left out of a patch stays as it is.

/// What makes a camera mail or upload, as its schedule names it.
abstract final class Trigger {
  static const motion = 'motion';
  static const person = 'person';
  static const vehicle = 'vehicle';
  static const pet = 'pet';

  /// Around the clock, whatever happens.
  static const timer = 'timer';
}

/// One trigger's week: [hours] is 168 characters, `1` where it's on.
class AlarmWeek extends Equatable {
  const AlarmWeek({required this.trigger, required this.hours});

  factory AlarmWeek.fromJson(Json j) =>
      AlarmWeek(trigger: j['trigger'] as String, hours: j['hours'] as String);

  factory AlarmWeek.always(String trigger) =>
      AlarmWeek(trigger: trigger, hours: '1' * weekHours);

  factory AlarmWeek.never(String trigger) =>
      AlarmWeek(trigger: trigger, hours: '0' * weekHours);

  final String trigger;
  final String hours;

  int get count => '1'.allMatches(hours).length;
  bool get always => count == weekHours;
  bool get never => count == 0;

  /// Hour [hour] (0–23) of [day] (0 = Sunday).
  bool on(int day, int hour) => hours.codeUnitAt(day * 24 + hour) == 0x31;

  AlarmWeek withHours(String next) => AlarmWeek(trigger: trigger, hours: next);

  Json toJson() => {'trigger': trigger, 'hours': hours};

  @override
  List<Object?> get props => [trigger, hours];
}

List<AlarmWeek> _weeks(Object? v) =>
    asJsonList(v).map(AlarmWeek.fromJson).toList();

/// [base] with [changes] in place of the weeks they name.
List<AlarmWeek> weeksWith(List<AlarmWeek> base, List<AlarmWeek> changes) => [
  for (final w in base)
    changes.where((c) => c.trigger == w.trigger).firstOrNull ?? w,
];

/// A test mail or upload. [reason]: `unreachable`, `tls`, `login`,
/// `refused` or `failed`.
class TestOutcome extends Equatable {
  const TestOutcome({required this.ok, this.reason});

  factory TestOutcome.fromJson(Json j) =>
      TestOutcome(ok: j['ok'] as bool, reason: j['reason'] as String?);

  final bool ok;
  final String? reason;

  Json toJson() => {'ok': ok, 'reason': ?reason};

  @override
  List<Object?> get props => [ok, reason];
}

// --------------------------------------------------------- the camera's email

abstract final class EmailAttachment {
  static const none = 'none';
  static const picture = 'picture';
  static const video = 'video';
}

/// `GET /v1/cameras/{id}/email`.
class CameraEmail extends Equatable {
  const CameraEmail({
    required this.revision,
    required this.enabled,
    required this.server,
    required this.port,
    required this.tls,
    required this.username,
    required this.hasPassword,
    required this.senderName,
    required this.recipients,
    required this.attachment,
    required this.attachments,
    required this.intervalSeconds,
    required this.intervals,
    required this.schedule,
    this.masked = false,
  });

  factory CameraEmail.fromJson(Json j) => CameraEmail(
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool,
    server: j['server'] as String,
    port: asInt(j['port']),
    tls: j['tls'] as bool,
    username: j['username'] as String,
    hasPassword: j['hasPassword'] as bool,
    senderName: j['senderName'] as String,
    recipients: asStrings(j['recipients']),
    attachment: j['attachment'] as String?,
    attachments: asStrings(j['attachments']),
    intervalSeconds: asInt(j['intervalSeconds']),
    intervals: ((j['intervals'] as List?) ?? const []).map(asInt).toList(),
    schedule: _weeks(j['schedule']),
    masked: j['masked'] as bool? ?? false,
  );

  final String revision;
  final bool enabled;
  final String server;
  final int port;
  final bool tls;

  /// The sender's address and login, as the camera shows it.
  final String username;
  final bool hasPassword;
  final String senderName;

  /// One per slot the camera has, `''` for an empty one.
  final List<String> recipients;

  /// Null when the camera's choice isn't one the hub names.
  final String? attachment;
  final List<String> attachments;
  final int intervalSeconds;
  final List<int> intervals;
  final List<AlarmWeek> schedule;

  /// Logins and addresses read back masked: replaced, never shown back.
  final bool masked;

  /// It mails: on, with a server and someone to mail.
  bool get active =>
      enabled && server.isNotEmpty && recipients.any((r) => r.isNotEmpty);

  /// What the camera should show once [p] is written (masked fields as
  /// they were when left out).
  CameraEmail applied(CameraEmailPatch p, String nextRevision) => CameraEmail(
    revision: nextRevision,
    enabled: p.enabled ?? enabled,
    server: p.server ?? server,
    port: p.port ?? port,
    tls: p.tls ?? tls,
    username: p.username ?? username,
    hasPassword: p.password == null ? hasPassword : p.password!.isNotEmpty,
    senderName: p.senderName ?? senderName,
    recipients: [
      for (final (i, r) in recipients.indexed)
        (p.recipients != null && i < p.recipients!.length
                ? p.recipients![i]
                : null) ??
            r,
    ],
    attachment: p.attachment ?? attachment,
    attachments: attachments,
    intervalSeconds: p.intervalSeconds ?? intervalSeconds,
    intervals: intervals,
    schedule: p.schedule == null ? schedule : weeksWith(schedule, p.schedule!),
    masked: masked,
  );

  Json toJson() => {
    'revision': revision,
    'enabled': enabled,
    'server': server,
    'port': port,
    'tls': tls,
    'username': username,
    'hasPassword': hasPassword,
    'senderName': senderName,
    'recipients': recipients,
    'attachment': attachment,
    'attachments': attachments,
    'intervalSeconds': intervalSeconds,
    'intervals': intervals,
    'schedule': [for (final w in schedule) w.toJson()],
    if (masked) 'masked': true,
  };

  @override
  List<Object?> get props => [
    revision,
    enabled,
    server,
    port,
    tls,
    username,
    hasPassword,
    senderName,
    recipients,
    attachment,
    attachments,
    intervalSeconds,
    intervals,
    schedule,
    masked,
  ];
}

/// `PUT /v1/cameras/{id}/email`: what's null stays as it is.
class CameraEmailPatch extends Equatable {
  const CameraEmailPatch({
    required this.revision,
    this.enabled,
    this.server,
    this.port,
    this.tls,
    this.username,
    this.password,
    this.senderName,
    this.recipients,
    this.attachment,
    this.intervalSeconds,
    this.schedule,
  });

  factory CameraEmailPatch.fromJson(Json j) => CameraEmailPatch(
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool?,
    server: j['server'] as String?,
    port: j['port'] == null ? null : asInt(j['port']),
    tls: j['tls'] as bool?,
    username: j['username'] as String?,
    password: j['password'] as String?,
    senderName: j['senderName'] as String?,
    recipients: (j['recipients'] as List?)?.cast<String?>(),
    attachment: j['attachment'] as String?,
    intervalSeconds: j['intervalSeconds'] == null
        ? null
        : asInt(j['intervalSeconds']),
    schedule: j['schedule'] == null ? null : _weeks(j['schedule']),
  );

  final String revision;
  final bool? enabled;
  final String? server;
  final int? port;
  final bool? tls;
  final String? username;

  /// Write-only: replaces the password; `''` clears it.
  final String? password;
  final String? senderName;

  /// One per slot: an address, `''` to empty it, null to keep it.
  final List<String?>? recipients;
  final String? attachment;
  final int? intervalSeconds;

  /// The weeks to change; triggers left out stay.
  final List<AlarmWeek>? schedule;

  bool get empty =>
      enabled == null &&
      server == null &&
      port == null &&
      tls == null &&
      username == null &&
      password == null &&
      senderName == null &&
      recipients == null &&
      attachment == null &&
      intervalSeconds == null &&
      schedule == null;

  Json toJson() => {
    'revision': revision,
    'enabled': ?enabled,
    'server': ?server,
    'port': ?port,
    'tls': ?tls,
    'username': ?username,
    'password': ?password,
    'senderName': ?senderName,
    'recipients': ?recipients,
    'attachment': ?attachment,
    'intervalSeconds': ?intervalSeconds,
    if (schedule != null) 'schedule': [for (final w in schedule!) w.toJson()],
  };

  @override
  List<Object?> get props => [
    revision,
    enabled,
    server,
    port,
    tls,
    username,
    password,
    senderName,
    recipients,
    attachment,
    intervalSeconds,
    schedule,
  ];
}

// ------------------------------------------------------------ the camera's FTP

abstract final class FtpSecurity {
  /// Plain FTP: the login crosses the network unencrypted.
  static const ftp = 'ftp';

  /// Explicit TLS only.
  static const ftps = 'ftps';
}

abstract final class FtpTransfer {
  static const auto = 'auto';
  static const active = 'active';
  static const passive = 'passive';
}

abstract final class FtpContent {
  static const videoAndPictures = 'videoAndPictures';
  static const video = 'video';
  static const pictures = 'pictures';
}

/// `GET /v1/cameras/{id}/ftp`.
class CameraFtp extends Equatable {
  const CameraFtp({
    required this.revision,
    required this.enabled,
    required this.server,
    required this.port,
    required this.security,
    required this.securities,
    required this.transfer,
    required this.anonymous,
    required this.username,
    required this.hasPassword,
    required this.folder,
    required this.stream,
    required this.streams,
    required this.content,
    required this.contents,
    required this.pictureIntervalSeconds,
    required this.pictureIntervals,
    required this.schedule,
    this.masked = false,
    this.cloudRecording = false,
  });

  factory CameraFtp.fromJson(Json j) => CameraFtp(
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool,
    server: j['server'] as String,
    port: asInt(j['port']),
    security: j['security'] as String,
    securities: asStrings(j['securities']),
    transfer: j['transfer'] as String,
    anonymous: j['anonymous'] as bool,
    username: j['username'] as String,
    hasPassword: j['hasPassword'] as bool,
    folder: j['folder'] as String,
    stream: j['stream'] as String,
    streams: asStrings(j['streams']),
    content: j['content'] as String,
    contents: asStrings(j['contents']),
    pictureIntervalSeconds: asInt(j['pictureIntervalSeconds']),
    pictureIntervals: ((j['pictureIntervals'] as List?) ?? const [])
        .map(asInt)
        .toList(),
    schedule: _weeks(j['schedule']),
    masked: j['masked'] as bool? ?? false,
    cloudRecording: j['cloudRecording'] as bool? ?? false,
  );

  final String revision;
  final bool enabled;
  final String server;
  final int port;
  final String security;
  final List<String> securities;
  final String transfer;
  final bool anonymous;
  final String username;
  final bool hasPassword;

  /// `a/b`, no leading or trailing `/`.
  final String folder;

  /// `main` or `sub`; pictures alone have none.
  final String stream;
  final List<String> streams;
  final String content;
  final List<String> contents;
  final int pictureIntervalSeconds;
  final List<int> pictureIntervals;
  final List<AlarmWeek> schedule;
  final bool masked;

  /// Camstead's cloud recording uses the camera's FTP (Phone only): it
  /// can't be changed until its plan ends.
  final bool cloudRecording;

  /// It uploads to the owner's server: on, with a server.
  bool get active => enabled && server.isNotEmpty;

  bool get pictures => content != FtpContent.video;

  CameraFtp applied(CameraFtpPatch p, String nextRevision) => CameraFtp(
    revision: nextRevision,
    enabled: p.enabled ?? enabled,
    server: p.server ?? server,
    port: p.port ?? port,
    security: p.security ?? security,
    securities: securities,
    transfer: p.transfer ?? transfer,
    anonymous: p.anonymous ?? anonymous,
    username: p.username ?? username,
    hasPassword: p.password == null ? hasPassword : p.password!.isNotEmpty,
    folder: p.folder ?? folder,
    stream: p.stream ?? stream,
    streams: streams,
    content: p.content ?? content,
    contents: contents,
    pictureIntervalSeconds: p.pictureIntervalSeconds ?? pictureIntervalSeconds,
    pictureIntervals: pictureIntervals,
    schedule: p.schedule == null ? schedule : weeksWith(schedule, p.schedule!),
    masked: masked,
    cloudRecording: cloudRecording,
  );

  Json toJson() => {
    'revision': revision,
    'enabled': enabled,
    'server': server,
    'port': port,
    'security': security,
    'securities': securities,
    'transfer': transfer,
    'anonymous': anonymous,
    'username': username,
    'hasPassword': hasPassword,
    'folder': folder,
    'stream': stream,
    'streams': streams,
    'content': content,
    'contents': contents,
    'pictureIntervalSeconds': pictureIntervalSeconds,
    'pictureIntervals': pictureIntervals,
    'schedule': [for (final w in schedule) w.toJson()],
    if (masked) 'masked': true,
    if (cloudRecording) 'cloudRecording': true,
  };

  @override
  List<Object?> get props => [
    revision,
    enabled,
    server,
    port,
    security,
    securities,
    transfer,
    anonymous,
    username,
    hasPassword,
    folder,
    stream,
    streams,
    content,
    contents,
    pictureIntervalSeconds,
    pictureIntervals,
    schedule,
    masked,
    cloudRecording,
  ];
}

/// `PUT /v1/cameras/{id}/ftp`: what's null stays as it is.
class CameraFtpPatch extends Equatable {
  const CameraFtpPatch({
    required this.revision,
    this.enabled,
    this.server,
    this.port,
    this.security,
    this.transfer,
    this.anonymous,
    this.username,
    this.password,
    this.folder,
    this.stream,
    this.content,
    this.pictureIntervalSeconds,
    this.schedule,
  });

  factory CameraFtpPatch.fromJson(Json j) => CameraFtpPatch(
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool?,
    server: j['server'] as String?,
    port: j['port'] == null ? null : asInt(j['port']),
    security: j['security'] as String?,
    transfer: j['transfer'] as String?,
    anonymous: j['anonymous'] as bool?,
    username: j['username'] as String?,
    password: j['password'] as String?,
    folder: j['folder'] as String?,
    stream: j['stream'] as String?,
    content: j['content'] as String?,
    pictureIntervalSeconds: j['pictureIntervalSeconds'] == null
        ? null
        : asInt(j['pictureIntervalSeconds']),
    schedule: j['schedule'] == null ? null : _weeks(j['schedule']),
  );

  final String revision;
  final bool? enabled;
  final String? server;
  final int? port;
  final String? security;
  final String? transfer;
  final bool? anonymous;
  final String? username;

  /// Write-only: replaces the password; `''` clears it.
  final String? password;
  final String? folder;
  final String? stream;
  final String? content;
  final int? pictureIntervalSeconds;
  final List<AlarmWeek>? schedule;

  bool get empty =>
      enabled == null &&
      server == null &&
      port == null &&
      security == null &&
      transfer == null &&
      anonymous == null &&
      username == null &&
      password == null &&
      folder == null &&
      stream == null &&
      content == null &&
      pictureIntervalSeconds == null &&
      schedule == null;

  Json toJson() => {
    'revision': revision,
    'enabled': ?enabled,
    'server': ?server,
    'port': ?port,
    'security': ?security,
    'transfer': ?transfer,
    'anonymous': ?anonymous,
    'username': ?username,
    'password': ?password,
    'folder': ?folder,
    'stream': ?stream,
    'content': ?content,
    'pictureIntervalSeconds': ?pictureIntervalSeconds,
    if (schedule != null) 'schedule': [for (final w in schedule!) w.toJson()],
  };

  @override
  List<Object?> get props => [
    revision,
    enabled,
    server,
    port,
    security,
    transfer,
    anonymous,
    username,
    password,
    folder,
    stream,
    content,
    pictureIntervalSeconds,
    schedule,
  ];
}

// --------------------------------------------------------- the hub's own mail

abstract final class SmtpSecurity {
  /// TLS from the first byte (port 465).
  static const tls = 'tls';

  /// Plain, then STARTTLS (port 587).
  static const starttls = 'starttls';

  /// No encryption: a relay on the home network.
  static const none = 'none';
}

/// The hub's choices for "at most one mail per camera this often" (s).
const hubEmailIntervals = [30, 60, 300, 600, 1800, 3600];

/// The hub mails at most this many addresses.
const hubEmailMaxRecipients = 5;

/// One camera's mail: which detections ([Detection] values).
class HubEmailCamera extends Equatable {
  const HubEmailCamera({required this.cameraId, required this.kinds});

  factory HubEmailCamera.fromJson(Json j) => HubEmailCamera(
    cameraId: j['cameraId'] as String,
    kinds: asStrings(j['kinds']),
  );

  final String cameraId;
  final List<String> kinds;

  Json toJson() => {'cameraId': cameraId, 'kinds': kinds};

  @override
  List<Object?> get props => [cameraId, kinds];
}

List<HubEmailCamera> _cameras(Object? v) =>
    asJsonList(v).map(HubEmailCamera.fromJson).toList();

/// `GET /v1/hub/email`.
class HubEmail extends Equatable {
  const HubEmail({
    required this.available,
    required this.enabled,
    required this.server,
    required this.port,
    required this.security,
    required this.username,
    required this.hasPassword,
    required this.from,
    required this.recipients,
    required this.intervalSeconds,
    required this.picture,
    required this.cameras,
    this.quietHours,
    this.lastSentAt,
    this.lastError,
  });

  factory HubEmail.fromJson(Json j) => HubEmail(
    available: j['available'] as bool,
    enabled: j['enabled'] as bool,
    server: j['server'] as String,
    port: asInt(j['port']),
    security: j['security'] as String,
    username: j['username'] as String,
    hasPassword: j['hasPassword'] as bool,
    from: j['from'] as String,
    recipients: asStrings(j['recipients']),
    intervalSeconds: asInt(j['intervalSeconds']),
    picture: j['picture'] as bool,
    quietHours: j['quietHours'] == null
        ? null
        : GuestHours.fromJson(asJson(j['quietHours'])),
    cameras: _cameras(j['cameras']),
    lastSentAt: parseTimeOrNull(j['lastSentAt']),
    lastError: j['lastError'] as String?,
  );

  /// This hub can mail (not the hub inside the app in Phone only).
  final bool available;
  final bool enabled;
  final String server;
  final int port;
  final String security;
  final String username;
  final bool hasPassword;
  final String from;
  final List<String> recipients;
  final int intervalSeconds;
  final bool picture;
  final GuestHours? quietHours;
  final List<HubEmailCamera> cameras;
  final DateTime? lastSentAt;
  final String? lastError;

  List<String> kindsOf(String cameraId) =>
      cameras.where((c) => c.cameraId == cameraId).firstOrNull?.kinds ??
      const [];

  /// The same settings to save (the password left out: kept).
  HubEmailRequest get request => HubEmailRequest(
    enabled: enabled,
    server: server,
    port: port,
    security: security,
    username: username,
    from: from,
    recipients: recipients,
    intervalSeconds: intervalSeconds,
    picture: picture,
    quietHours: quietHours,
    cameras: cameras,
  );

  Json toJson() => {
    'available': available,
    'enabled': enabled,
    'server': server,
    'port': port,
    'security': security,
    'username': username,
    'hasPassword': hasPassword,
    'from': from,
    'recipients': recipients,
    'intervalSeconds': intervalSeconds,
    'picture': picture,
    if (quietHours != null) 'quietHours': quietHours!.toJson(),
    'cameras': [for (final c in cameras) c.toJson()],
    'lastSentAt': formatTimeOrNull(lastSentAt),
    'lastError': lastError,
  };

  @override
  List<Object?> get props => [
    available,
    enabled,
    server,
    port,
    security,
    username,
    hasPassword,
    from,
    recipients,
    intervalSeconds,
    picture,
    quietHours,
    cameras,
    lastSentAt,
    lastError,
  ];
}

/// `PUT /v1/hub/email`: the whole settings; a null [password] keeps the
/// saved one, `''` clears it.
class HubEmailRequest extends Equatable {
  const HubEmailRequest({
    required this.enabled,
    required this.server,
    required this.port,
    required this.security,
    required this.from,
    required this.recipients,
    required this.intervalSeconds,
    required this.picture,
    required this.cameras,
    this.username = '',
    this.password,
    this.quietHours,
  });

  factory HubEmailRequest.fromJson(Json j) => HubEmailRequest(
    enabled: j['enabled'] as bool,
    server: j['server'] as String,
    port: asInt(j['port']),
    security: j['security'] as String,
    username: j['username'] as String? ?? '',
    password: j['password'] as String?,
    from: j['from'] as String,
    recipients: asStrings(j['recipients']),
    intervalSeconds: asInt(j['intervalSeconds']),
    picture: j['picture'] as bool,
    quietHours: j['quietHours'] == null
        ? null
        : GuestHours.fromJson(asJson(j['quietHours'])),
    cameras: _cameras(j['cameras']),
  );

  final bool enabled;
  final String server;
  final int port;
  final String security;
  final String username;
  final String? password;
  final String from;
  final List<String> recipients;
  final int intervalSeconds;
  final bool picture;
  final GuestHours? quietHours;
  final List<HubEmailCamera> cameras;

  HubEmailRequest copyWith({
    bool? enabled,
    String? server,
    int? port,
    String? security,
    String? username,
    String? password,
    bool clearPassword = false,
    String? from,
    List<String>? recipients,
    int? intervalSeconds,
    bool? picture,
    GuestHours? quietHours,
    bool clearQuietHours = false,
    List<HubEmailCamera>? cameras,
  }) => HubEmailRequest(
    enabled: enabled ?? this.enabled,
    server: server ?? this.server,
    port: port ?? this.port,
    security: security ?? this.security,
    username: username ?? this.username,
    password: clearPassword ? null : password ?? this.password,
    from: from ?? this.from,
    recipients: recipients ?? this.recipients,
    intervalSeconds: intervalSeconds ?? this.intervalSeconds,
    picture: picture ?? this.picture,
    quietHours: clearQuietHours ? null : quietHours ?? this.quietHours,
    cameras: cameras ?? this.cameras,
  );

  /// [cameraId] mails for [kinds] (none: it isn't listed).
  HubEmailRequest withKinds(String cameraId, List<String> kinds) => copyWith(
    cameras: [
      for (final c in cameras)
        if (c.cameraId != cameraId) c,
      if (kinds.isNotEmpty) HubEmailCamera(cameraId: cameraId, kinds: kinds),
    ],
  );

  Json toJson() => {
    'enabled': enabled,
    'server': server,
    'port': port,
    'security': security,
    'username': username,
    'password': ?password,
    'from': from,
    'recipients': recipients,
    'intervalSeconds': intervalSeconds,
    'picture': picture,
    if (quietHours != null) 'quietHours': quietHours!.toJson(),
    'cameras': [for (final c in cameras) c.toJson()],
  };

  @override
  List<Object?> get props => [
    enabled,
    server,
    port,
    security,
    username,
    password,
    from,
    recipients,
    intervalSeconds,
    picture,
    quietHours,
    cameras,
  ];
}
