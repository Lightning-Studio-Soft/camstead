import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:equatable/equatable.dart';

/// Wire types of the hub API (contracts/hub-api.md). Every one round-trips
/// its fixture in contracts/fixtures/hub/ unchanged
/// (test/contracts/hub_fixtures_test.dart). Response types write nullable
/// fields as explicit `null`, like the hub; request types omit optional
/// fields that aren't set.

enum HubMode {
  home,
  away;

  static HubMode fromWire(Object? v) => v == 'away' ? away : home;
}

/// What this phone may do on a hub (ADR 0009). The hub enforces it; the app
/// only hides what the role can't use.
enum HubRole {
  owner,
  admin,
  member,
  viewer,
  guest;

  /// An unknown role from a newer hub gets the least: a viewer.
  static HubRole fromWire(Object? v) =>
      values.firstWhere((r) => r.name == v, orElse: () => viewer);

  /// Cameras, groups, storage, automation, the activity log and people.
  bool get manages => this == owner || this == admin;

  /// Camera controls, Home/Away, presence and clip edits.
  bool get controls => manages || this == member;

  /// Roles this one may give in an invite or an edit (never owner: that's
  /// a hand-over).
  List<HubRole> get grantable => switch (this) {
    owner => const [admin, member, viewer, guest],
    admin => const [member, viewer, guest],
    _ => const [],
  };

  /// May edit or remove a device that has [other].
  bool canEdit(HubRole other) => grantable.contains(other);
}

enum CameraStatus {
  online('online'),
  offline('offline'),
  connecting('connecting'),
  authFailed('auth_failed'),

  /// Reachable but asleep: no video, pictures, events or PTZ.
  privacy('privacy');

  CameraStatus(this.wire);
  final String wire;

  static CameraStatus fromWire(Object? v) =>
      values.firstWhere((s) => s.wire == v, orElse: () => CameraStatus.offline);
}

/// Detection kinds the app words and colors. Unknown ones still round-trip
/// as strings.
abstract final class Detection {
  static const motion = 'motion';
  static const person = 'person';
  static const vehicle = 'vehicle';
  static const pet = 'pet';
  static const visitor = 'visitor';
  static const cry = 'cry';

  /// A loud sound the hub heard (ADR 0117).
  static const sound = 'sound';
}

/// `GET /v1/hub`.
class HubInfo extends Equatable {
  const HubInfo({
    required this.id,
    required this.name,
    required this.version,
    required this.time,
    required this.cameraCount,
    required this.mode,
    required this.publicKey,
    this.lanAddresses = const [],
    this.vpnAddresses = const [],
    this.helperUrl,
  });

  factory HubInfo.fromJson(Json j) => HubInfo(
    id: j['id'] as String,
    name: j['name'] as String,
    version: j['version'] as String,
    time: parseTime(j['time']),
    cameraCount: asInt(j['cameraCount']),
    mode: HubMode.fromWire(j['mode']),
    publicKey: j['publicKey'] as String,
    lanAddresses: asStrings(j['lanAddresses']),
    vpnAddresses: asStrings(j['vpnAddresses']),
    helperUrl: j['helperUrl'] as String?,
  );

  final String id;
  final String name;
  final String version;
  final DateTime time;
  final int cameraCount;
  final HubMode mode;

  /// The hub's Ed25519 identity key (base64url).
  final String publicKey;

  /// `host:port` on the home network.
  final List<String> lanAddresses;

  /// `host:port` that work away from home through the owner's VPN.
  final List<String> vpnAddresses;

  /// The rendezvous + push relay this hub uses; null when it has none.
  final String? helperUrl;

  HubInfo copyWith({String? name, HubMode? mode, int? cameraCount}) => HubInfo(
    id: id,
    name: name ?? this.name,
    version: version,
    time: time,
    cameraCount: cameraCount ?? this.cameraCount,
    mode: mode ?? this.mode,
    publicKey: publicKey,
    lanAddresses: lanAddresses,
    vpnAddresses: vpnAddresses,
    helperUrl: helperUrl,
  );

  Json toJson() => {
    'id': id,
    'name': name,
    'version': version,
    'time': formatTime(time),
    'cameraCount': cameraCount,
    'mode': mode.name,
    'publicKey': publicKey,
    'lanAddresses': lanAddresses,
    'vpnAddresses': vpnAddresses,
    'helperUrl': ?helperUrl,
  };

  @override
  List<Object?> get props => [
    id,
    name,
    version,
    time,
    cameraCount,
    mode,
    publicKey,
    lanAddresses,
    vpnAddresses,
    helperUrl,
  ];
}

/// How the hub is reached away from home (ADR 0014).
enum CloudMode {
  /// Camstead's hosted helpers (mycamstead.com).
  camstead,

  /// The owner's own helper.
  custom,

  /// Home network (and VPN) only.
  off;

  static CloudMode fromWire(Object? v) =>
      values.firstWhere((m) => m.name == v, orElse: () => off);
}

enum CloudStatus {
  off,
  connecting,
  online;

  static CloudStatus fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => off);
}

/// `GET /v1/hub/cloud` (owner).
class CloudSettings extends Equatable {
  const CloudSettings({
    required this.mode,
    required this.chosen,
    required this.locked,
    required this.status,
    this.url,
  });

  factory CloudSettings.fromJson(Json j) => CloudSettings(
    mode: CloudMode.fromWire(j['mode']),
    url: j['url'] as String?,
    chosen: j['chosen'] as bool? ?? false,
    locked: j['locked'] as bool? ?? false,
    status: CloudStatus.fromWire(j['status']),
  );

  final CloudMode mode;

  /// The helper in use; null when off.
  final String? url;

  /// The owner has chosen (a fresh hub stays home only until then).
  final bool chosen;

  /// Set on the hub itself: the app can't change it.
  final bool locked;
  final CloudStatus status;

  Json toJson() => {
    'mode': mode.name,
    'url': ?url,
    'chosen': chosen,
    'locked': locked,
    'status': status.name,
  };

  @override
  List<Object?> get props => [mode, url, chosen, locked, status];
}

/// `PUT /v1/hub/cloud` (owner).
class CloudRequest extends Equatable {
  const CloudRequest({required this.mode, this.url});

  factory CloudRequest.fromJson(Json j) => CloudRequest(
    mode: CloudMode.fromWire(j['mode']),
    url: j['url'] as String?,
  );

  final CloudMode mode;

  /// For [CloudMode.custom]: the helper's base URL.
  final String? url;

  Json toJson() => {'mode': mode.name, 'url': ?url};

  @override
  List<Object?> get props => [mode, url];
}

/// A camera's alerts through Camstead cloud (`CloudAlerts`).
enum CloudAlertState {
  /// The camera posts its alerts (Away mode).
  armed,

  /// Set up, quiet at home.
  home,

  /// No phone can receive them (none registered for push).
  noPhone,

  /// The camera can't post alerts by itself.
  unsupported,

  /// The camera or the cloud didn't take it; the hub tries again.
  failed;

  static CloudAlertState fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => failed);
}

class CloudAlertCamera extends Equatable {
  const CloudAlertCamera({required this.cameraId, required this.state});

  factory CloudAlertCamera.fromJson(Json j) => CloudAlertCamera(
    cameraId: j['cameraId'] as String,
    state: CloudAlertState.fromWire(j['state']),
  );

  final String cameraId;
  final CloudAlertState state;

  Json toJson() => {'cameraId': cameraId, 'state': state.name};

  @override
  List<Object?> get props => [cameraId, state];
}

/// `GET`/`PUT /v1/alerts/cloud` (ADR 0018): the hub inside the app runs
/// only while the app does, so its cameras post their own alerts to
/// Camstead cloud, which pushes them to the phone.
class CloudAlerts extends Equatable {
  const CloudAlerts({this.enabled = false, this.cameras = const []});

  factory CloudAlerts.fromJson(Json j) => CloudAlerts(
    enabled: j['enabled'] as bool? ?? false,
    cameras: [
      for (final c in (j['cameras'] as List?) ?? const [])
        CloudAlertCamera.fromJson(asJson(c)),
    ],
  );

  final bool enabled;
  final List<CloudAlertCamera> cameras;

  Json toJson() => {
    'enabled': enabled,
    'cameras': [for (final c in cameras) c.toJson()],
  };

  @override
  List<Object?> get props => [enabled, cameras];
}

class CloudAlertsRequest extends Equatable {
  const CloudAlertsRequest({required this.enabled});

  factory CloudAlertsRequest.fromJson(Json j) =>
      CloudAlertsRequest(enabled: j['enabled'] as bool);

  final bool enabled;

  Json toJson() => {'enabled': enabled};

  @override
  List<Object?> get props => [enabled];
}

/// `GET /v1/ice`: ICE servers for live video away from home.
class IceConfig extends Equatable {
  const IceConfig({
    required this.iceServers,
    required this.expiresAt,
    this.relay,
  });

  factory IceConfig.fromJson(Json j) => IceConfig(
    iceServers: [
      for (final s in (j['iceServers'] as List? ?? const []))
        IceServer.fromJson(asJson(s)),
    ],
    expiresAt: parseTime(j['expiresAt']),
    relay: j['relay'] == null ? null : RelayStatus.fromJson(asJson(j['relay'])),
  );

  final List<IceServer> iceServers;

  /// When the TURN credentials stop working.
  final DateTime expiresAt;

  /// The home's free relay allowance on Camstead cloud (ADR 0015); null when
  /// Camstead's relay isn't in use.
  final RelayStatus? relay;

  /// The `iceServers` list `RTCPeerConnection` takes.
  List<Map<String, dynamic>> get webRtc => [
    for (final s in iceServers) s.toJson(),
  ];

  /// Whether a TURN server is among them (else only STUN).
  bool get hasTurn => iceServers.any(
    (s) => s.urls.any((u) => u.startsWith('turn:') || u.startsWith('turns:')),
  );

  Json toJson() => {
    'iceServers': [for (final s in iceServers) s.toJson()],
    'expiresAt': formatTime(expiresAt),
    if (relay != null) 'relay': relay!.toJson(),
  };

  @override
  List<Object?> get props => [iceServers, expiresAt, relay];
}

/// Where a home stands with Camstead's relay this month (contracts/relay.md).
enum RelayState {
  ok,
  warning,
  limited,
  paused,
  unavailable;

  static RelayState fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => unavailable);

  /// Live video and video downloads over a TURN relay wait.
  bool get blocksVideo => this == limited || this == paused;
}

class RelayStatus extends Equatable {
  const RelayStatus({
    required this.state,
    this.usedBytes,
    this.limitBytes,
    this.resetsAt,
  });

  factory RelayStatus.fromJson(Json j) => RelayStatus(
    state: RelayState.fromWire(j['state']),
    usedBytes: j['usedBytes'] as int?,
    limitBytes: j['limitBytes'] as int?,
    resetsAt: parseTimeOrNull(j['resetsAt']),
  );

  final RelayState state;
  final int? usedBytes;
  final int? limitBytes;
  final DateTime? resetsAt;

  /// 0–1 of the allowance, when known.
  double? get used {
    final u = usedBytes;
    final l = limitBytes;
    if (u == null || l == null || l <= 0) return null;
    return (u / l).clamp(0, 1).toDouble();
  }

  Json toJson() => {
    'state': state.name,
    'usedBytes': ?usedBytes,
    'limitBytes': ?limitBytes,
    if (resetsAt != null) 'resetsAt': formatTime(resetsAt!),
  };

  @override
  List<Object?> get props => [state, usedBytes, limitBytes, resetsAt];
}

/// `POST /v1/relay/ice` (cloud API, hub-signed). The app never sends it;
/// here so the shared fixture round-trips from Dart too.
class RelayIceRequest extends Equatable {
  const RelayIceRequest({required this.deviceId});

  factory RelayIceRequest.fromJson(Json j) =>
      RelayIceRequest(deviceId: j['deviceId'] as String);

  final String deviceId;

  Json toJson() => {'deviceId': deviceId};

  @override
  List<Object?> get props => [deviceId];
}

class IceServer extends Equatable {
  const IceServer({required this.urls, this.username, this.credential});

  factory IceServer.fromJson(Json j) => IceServer(
    urls: asStrings(j['urls']),
    username: j['username'] as String?,
    credential: j['credential'] as String?,
  );

  /// `stun:host:port` or `turn:host:port?transport=…`.
  final List<String> urls;
  final String? username;
  final String? credential;

  Json toJson() => {
    'urls': urls,
    'username': ?username,
    'credential': ?credential,
  };

  @override
  List<Object?> get props => [urls, username, credential];

  @override
  String toString() =>
      'IceServer($urls, ${credential == null ? 'no credential' : 'credential'})';
}

class PtzCapabilities extends Equatable {
  const PtzCapabilities({
    this.pan = false,
    this.tilt = false,
    this.zoom = false,
    this.presets = false,
    this.guard = false,
    this.patrol = false,
    this.tracking = false,
    this.calibrate = false,
  });

  factory PtzCapabilities.fromJson(Json j) => PtzCapabilities(
    pan: j['pan'] as bool? ?? false,
    tilt: j['tilt'] as bool? ?? false,
    zoom: j['zoom'] as bool? ?? false,
    presets: j['presets'] as bool? ?? false,
    guard: j['guard'] as bool? ?? false,
    patrol: j['patrol'] as bool? ?? false,
    tracking: j['tracking'] as bool? ?? false,
    calibrate: j['calibrate'] as bool? ?? false,
  );

  final bool pan;
  final bool tilt;
  final bool zoom;

  /// Saved positions (`/ptz/presets`; an external driver's can't be listed).
  final bool presets;

  // PTZ guard, patrol, tracking and calibration (2026-10-17).
  /// A guard position (`/ptz/guard`).
  final bool guard;

  /// A tour of presets (`/ptz/patrol`).
  final bool patrol;

  /// Follows what it detects: the `tracking` camera settings section.
  final bool tracking;

  /// Motor calibration (`/ptz/calibrate`).
  final bool calibrate;

  Json toJson() => {
    'pan': pan,
    'tilt': tilt,
    'zoom': zoom,
    'presets': presets,
    if (guard) 'guard': true,
    if (patrol) 'patrol': true,
    if (tracking) 'tracking': true,
    if (calibrate) 'calibrate': true,
  };

  @override
  List<Object?> get props => [
    pan,
    tilt,
    zoom,
    presets,
    guard,
    patrol,
    tracking,
    calibrate,
  ];
}

class CameraCapabilities extends Equatable {
  const CameraCapabilities({
    this.ptz,
    this.siren = false,
    this.light = false,
    this.talk = false,
    this.audio = false,
    this.snapshot = false,
    this.detections = const [],
    this.privacy = false,
    this.sdCard = false,
    this.alertWebhook = false,
    this.selfUpload = false,
    this.battery = false,
    this.detectionSettings = false,
    this.privacyMasks = false,
    this.cameraEmail = false,
    this.cameraFtp = false,
    this.sirenSettings = false,
    this.lightSettings = false,
    this.admin = const AdminCapabilities(),
    this.cameraRules = false,
    // ---- media and storage (2026-10-17)
    this.card = false,
    this.sounds = false,
    // ---- ONVIF v2 (2026-10-18, ADR 0051)
    this.codecSwitch = false,
    // ---- video through the maker's cloud (2026-10-21, ADR 0061)
    this.cloudVideo,
    // ---- TUTK at home (2026-10-23, ADR 0082)
    this.localVideo = false,
  });

  factory CameraCapabilities.fromJson(Json j) => CameraCapabilities(
    ptz: j['ptz'] == null ? null : PtzCapabilities.fromJson(asJson(j['ptz'])),
    siren: j['siren'] as bool? ?? false,
    light: j['light'] as bool? ?? false,
    talk: j['talk'] as bool? ?? false,
    audio: j['audio'] as bool? ?? false,
    snapshot: j['snapshot'] as bool? ?? false,
    detections: asStrings(j['detections']),
    privacy: j['privacy'] as bool? ?? false,
    sdCard: j['sdCard'] as bool? ?? false,
    alertWebhook: j['alertWebhook'] as bool? ?? false,
    selfUpload: j['selfUpload'] as bool? ?? false,
    battery: j['battery'] as bool? ?? false,
    detectionSettings: j['detectionSettings'] as bool? ?? false,
    privacyMasks: j['privacyMasks'] as bool? ?? false,
    cameraEmail: j['cameraEmail'] as bool? ?? false,
    cameraFtp: j['cameraFtp'] as bool? ?? false,
    sirenSettings: j['sirenSettings'] as bool? ?? false,
    lightSettings: j['lightSettings'] as bool? ?? false,
    admin: j['admin'] == null
        ? const AdminCapabilities()
        : AdminCapabilities.fromJson(asJson(j['admin'])),
    cameraRules: j['cameraRules'] as bool? ?? false,
    // ---- media and storage (2026-10-17)
    card: j['card'] as bool? ?? false,
    sounds: j['sounds'] as bool? ?? false,
    codecSwitch: j['codecSwitch'] as bool? ?? false,
    cloudVideo: j['cloudVideo'] as String?,
    localVideo: j['localVideo'] as bool? ?? false,
  );

  /// Null when the camera can't pan or tilt.
  final PtzCapabilities? ptz;
  final bool siren;
  final bool light;
  final bool talk;
  final bool audio;
  final bool snapshot;

  /// `motion`, `person`, `vehicle`, `pet`, `visitor`, `cry` ([Detection]).
  final List<String> detections;

  /// The camera has a privacy mode (`PUT /v1/cameras/{id}/privacy`).
  final bool privacy;

  /// Recordings on the camera's SD card.
  final bool sdCard;

  /// The camera can post its own alerts (alerts through Camstead cloud
  /// with no hub, `/v1/alerts/cloud`).
  final bool alertWebhook;

  /// The camera can upload its own video to Camstead cloud: cloud recording
  /// without a hub (ADR 0034).
  final bool selfUpload;

  /// A battery camera (behind a Reolink Home Hub): live video starts when
  /// someone watches, and each picture wakes it.
  final bool battery;

  /// Detection settings the hub can change (`/v1/cameras/{id}/detection`).
  final bool detectionSettings;

  /// Privacy masks (`/v1/cameras/{id}/privacy-masks`).
  final bool privacyMasks;

  // Email alerts and FTP uploads (delivery_dto.dart).

  /// The camera mails its own alerts (`/v1/cameras/{id}/email`).
  final bool cameraEmail;

  /// The camera uploads to the owner's FTP server (`/v1/cameras/{id}/ftp`).
  final bool cameraFtp;
  // Siren and light settings (2026-10-17).
  /// The camera's own siren settings: alarm switch, volume, schedule.
  final bool sirenSettings;

  /// The floodlight's brightness, modes, schedule and triggers.
  final bool lightSettings;

  /// Its users, time, firmware, restart, reset and network (admin_dto.dart,
  /// 2026-10-17).
  final AdminCapabilities admin;

  /// The camera's own rules, listed and switched (ADR 0042).
  final bool cameraRules;

  // ---- media and storage (2026-10-17; media_dto.dart)

  /// A card slot of its own (`/v1/cameras/{id}/card`), also with no card or
  /// an unformatted one in.
  final bool card;

  /// Its volumes, a doorbell's button sound, a Home Hub's tunes, chimes
  /// (`/v1/cameras/{id}/sounds`).
  final bool sounds;

  /// An encoder sends H.265 and can send H.264 instead: the owner switches
  /// it (`/v1/cameras/{id}/codec`, codec_dto.dart; ADR 0051).
  final bool codecSwitch;

  /// The maker whose cloud carries the camera's video (`ring`, ADR 0061):
  /// there is no local stream, and the owner turns it on per camera
  /// ([Camera.cloudVideo]). Null for every camera whose video is local.
  final String? cloudVideo;

  /// With [cloudVideo]: its video comes from home first (keys from the
  /// maker's cloud, ADR 0082), so live view plays without the owner's yes;
  /// [Camera.cloudVideo] is then only the maker's cloud when it isn't
  /// reachable at home.
  final bool localVideo;

  bool get canMove => ptz != null && (ptz!.pan || ptz!.tilt);

  Json toJson() => {
    'ptz': ptz?.toJson(),
    'siren': siren,
    'light': light,
    'talk': talk,
    if (audio) 'audio': true,
    'snapshot': snapshot,
    'detections': detections,
    if (privacy) 'privacy': true,
    if (sdCard) 'sdCard': true,
    if (alertWebhook) 'alertWebhook': true,
    if (selfUpload) 'selfUpload': true,
    if (battery) 'battery': true,
    if (detectionSettings) 'detectionSettings': true,
    if (privacyMasks) 'privacyMasks': true,
    if (cameraEmail) 'cameraEmail': true,
    if (cameraFtp) 'cameraFtp': true,
    if (sirenSettings) 'sirenSettings': true,
    if (lightSettings) 'lightSettings': true,
    if (!admin.isNone) 'admin': admin.toJson(),
    if (cameraRules) 'cameraRules': true,
    // ---- media and storage (2026-10-17)
    if (card) 'card': true,
    if (sounds) 'sounds': true,
    if (codecSwitch) 'codecSwitch': true,
    'cloudVideo': ?cloudVideo,
    if (localVideo) 'localVideo': true,
  };

  @override
  List<Object?> get props => [
    ptz,
    siren,
    light,
    talk,
    audio,
    snapshot,
    detections,
    privacy,
    sdCard,
    alertWebhook,
    selfUpload,
    battery,
    detectionSettings,
    privacyMasks,
    cameraEmail,
    cameraFtp,
    sirenSettings,
    lightSettings,
    admin,
    cameraRules,
    // ---- media and storage (2026-10-17)
    card,
    sounds,
    codecSwitch,
    cloudVideo,
    localVideo,
  ];
}

/// What the hub can do to a camera's administration (`capabilities.admin`).
class AdminCapabilities extends Equatable {
  const AdminCapabilities({
    this.users = false,
    this.time = false,
    this.firmware = false,
    this.restart = false,
    this.factoryReset = false,
    this.network = false,
    this.wifi = false,
  });

  factory AdminCapabilities.fromJson(Json j) => AdminCapabilities(
    users: j['users'] as bool? ?? false,
    time: j['time'] as bool? ?? false,
    firmware: j['firmware'] as bool? ?? false,
    restart: j['restart'] as bool? ?? false,
    factoryReset: j['factoryReset'] as bool? ?? false,
    network: j['network'] as bool? ?? false,
    wifi: j['wifi'] as bool? ?? false,
  );

  final bool users;
  final bool time;
  final bool firmware;
  final bool restart;
  final bool factoryReset;
  final bool network;

  /// Its Wi-Fi: the network, the signal, a switch (2026-10-18, ADR 0045).
  final bool wifi;

  bool get isNone =>
      !(users ||
          time ||
          firmware ||
          restart ||
          factoryReset ||
          network ||
          wifi);

  Json toJson() => {
    if (users) 'users': true,
    if (time) 'time': true,
    if (firmware) 'firmware': true,
    if (restart) 'restart': true,
    if (factoryReset) 'factoryReset': true,
    if (network) 'network': true,
    if (wifi) 'wifi': true,
  };

  @override
  List<Object?> get props => [
    users,
    time,
    firmware,
    restart,
    factoryReset,
    network,
    wifi,
  ];
}

class StreamInfo extends Equatable {
  const StreamInfo({
    required this.id,
    required this.codec,
    required this.width,
    required this.height,
    required this.fps,
    required this.bitrateKbps,
  });

  factory StreamInfo.fromJson(Json j) => StreamInfo(
    id: j['id'] as String,
    codec: j['codec'] as String,
    width: asInt(j['width']),
    height: asInt(j['height']),
    fps: asInt(j['fps']),
    bitrateKbps: asInt(j['bitrateKbps']),
  );

  /// `main` (HD) or `sub`.
  final String id;

  /// `h264` or `h265` (ADR 0049): what the stream sends.
  final String codec;
  final int width;
  final int height;
  final int fps;
  final int bitrateKbps;

  /// 16:9 when the hub doesn't know the size (plain RTSP cameras say 0).
  double get aspectRatio => width <= 0 || height <= 0 ? 16 / 9 : width / height;

  Json toJson() => {
    'id': id,
    'codec': codec,
    'width': width,
    'height': height,
    'fps': fps,
    'bitrateKbps': bitrateKbps,
  };

  @override
  List<Object?> get props => [id, codec, width, height, fps, bitrateKbps];
}

/// An RTSPS camera's TLS certificate, changed since it was added (ADR
/// 0055): SHA-256s in hex.
class CertificateChange extends Equatable {
  const CertificateChange({required this.pinned, required this.offered});

  factory CertificateChange.fromJson(Json j) => CertificateChange(
    pinned: j['pinned'] as String,
    offered: j['offered'] as String,
  );

  /// The one the hub trusts.
  final String pinned;

  /// The one the camera shows now (what the owner accepts).
  final String offered;

  Json toJson() => {'pinned': pinned, 'offered': offered};

  @override
  List<Object?> get props => [pinned, offered];
}

/// `POST /v1/cameras/{id}/certificate` (owner, ADR 0055): the certificate
/// the owner accepts, the `offered` one they were shown.
class CertificateAccept extends Equatable {
  const CertificateAccept(this.fingerprint);

  factory CertificateAccept.fromJson(Json j) =>
      CertificateAccept(j['fingerprint'] as String);

  final String fingerprint;

  Json toJson() => {'fingerprint': fingerprint};

  @override
  List<Object?> get props => [fingerprint];
}

/// Video through the maker's cloud, per camera (ADR 0061): off until the
/// owner turns it on, and no video is fetched from the maker's servers
/// before.
enum CloudVideo {
  /// Never answered: the app asks the first time the owner opens it.
  ask,
  on,

  /// "Not now": off, and not asked again (the settings have the switch).
  off;

  /// Null for anything else (a local camera has none).
  static CloudVideo? fromWire(Object? v) =>
      CloudVideo.values.where((c) => c.name == v).firstOrNull;
}

/// `PUT /v1/cameras/{id}/cloud-video` (owner, admin; ADR 0061).
class CloudVideoRequest extends Equatable {
  const CloudVideoRequest({required this.on});

  factory CloudVideoRequest.fromJson(Json j) =>
      CloudVideoRequest(on: j['on'] == true);

  final bool on;

  Json toJson() => {'on': on};

  @override
  List<Object?> get props => [on];
}

class Camera extends Equatable {
  const Camera({
    required this.id,
    required this.name,
    required this.brand,
    required this.host,
    required this.status,
    required this.capabilities,
    this.model,
    this.firmware,
    this.streams = const [],
    this.activity = const {},
    this.lastEventAt,
    this.needsPassword = false,
    this.certificateChanged,
    this.cloudVideo,
    this.privacyZones = const [],
  });

  factory Camera.fromJson(Json j) => Camera(
    id: j['id'] as String,
    name: j['name'] as String,
    brand: j['brand'] as String,
    model: j['model'] as String?,
    firmware: j['firmware'] as String?,
    host: j['host'] as String,
    status: CameraStatus.fromWire(j['status']),
    capabilities: CameraCapabilities.fromJson(asJson(j['capabilities'])),
    streams: asJsonList(j['streams']).map(StreamInfo.fromJson).toList(),
    activity: ((j['activity'] as Map?) ?? const {}).cast<String, bool>(),
    lastEventAt: parseTimeOrNull(j['lastEventAt']),
    needsPassword: j['needsPassword'] == true,
    certificateChanged: switch (j['certificateChanged']) {
      final Map<String, dynamic> c => CertificateChange.fromJson(c),
      _ => null,
    },
    cloudVideo: CloudVideo.fromWire(j['cloudVideo']),
    privacyZones: asJsonList(j['privacyZones']).map(MaskArea.fromJson).toList(),
  );

  final String id;
  final String name;
  final String brand;
  final String? model;
  final String? firmware;
  final String host;
  final CameraStatus status;
  final CameraCapabilities capabilities;
  final List<StreamInfo> streams;

  /// One flag per detection kind, true while active.
  final Map<String, bool> activity;
  final DateTime? lastEventAt;

  /// The hub lost its password (Phone only, after the phone's key was lost;
  /// ADR 0044): it waits for it (`HubRepository.setCameraPassword`).
  final bool needsPassword;

  /// The hub can't log in to it: the password is lost or changed. The owner
  /// gives it again in one line (`CameraPasswordsSheet`).
  bool get wantsPassword => needsPassword || status == CameraStatus.authFailed;

  /// Its login is the owner's TP-Link password (Tapo, ADR 0059): what the
  /// passwords sheet asks for.
  bool get takesCloudPassword => brand == 'tapo';

  /// An RTSPS camera shows another certificate than the one the hub
  /// trusts (ADR 0055): its video waits until the owner accepts it
  /// (`HubRepository.acceptCertificate`).
  final CertificateChange? certificateChanged;

  /// Its video comes only through its maker's cloud
  /// ([CameraCapabilities.cloudVideo], ADR 0061): whether the owner let
  /// it. Null for every other camera.
  final CloudVideo? cloudVideo;

  /// The hub's privacy zones (ADR 0112), drawn black over its video. The
  /// video itself still holds them. Empty when off or none.
  final List<MaskArea> privacyZones;

  /// The maker whose cloud carries its video (`ring`), when it has one.
  String? get cloudMaker => cloudVideo == null ? null : capabilities.cloudVideo;

  /// The maker whose account it signs in with (its cloud video's, or
  /// Vivint's and Roborock's: video on the home network, the login from
  /// the maker's cloud, ADR 0072, 0094), when it has one: "Sign in to …
  /// again" instead of its password.
  String? get signInMaker =>
      cloudMaker ?? (brand == 'vivint' || brand == 'roborock' ? brand : null);

  /// Its video waits for the owner to turn on video through the maker's
  /// cloud (ADR 0061): no live view is asked for meanwhile. Never for a
  /// camera whose video comes from home first (ADR 0082).
  bool get cloudVideoOff =>
      cloudVideo != null &&
      cloudVideo != CloudVideo.on &&
      !capabilities.localVideo;

  bool get isOnline => status == CameraStatus.online;

  bool get isPrivate => status == CameraStatus.privacy;

  /// Detection kinds active right now, in [CameraCapabilities.detections]
  /// order.
  List<String> get activeKinds => [
    for (final e in activity.entries)
      if (e.value) e.key,
  ];

  StreamInfo? stream(String id) {
    for (final s in streams) {
      if (s.id == id) return s;
    }
    return null;
  }

  bool get hasHd => stream('main') != null;

  Camera copyWith({
    String? name,
    String? host,
    CameraStatus? status,
    Map<String, bool>? activity,
    DateTime? lastEventAt,
    bool? needsPassword,
    CameraCapabilities? capabilities,
    List<StreamInfo>? streams,
    CertificateChange? certificateChanged,
    bool certificateAccepted = false,
    CloudVideo? cloudVideo,
    List<MaskArea>? privacyZones,
  }) => Camera(
    id: id,
    name: name ?? this.name,
    brand: brand,
    model: model,
    firmware: firmware,
    host: host ?? this.host,
    status: status ?? this.status,
    capabilities: capabilities ?? this.capabilities,
    streams: streams ?? this.streams,
    activity: activity ?? this.activity,
    lastEventAt: lastEventAt ?? this.lastEventAt,
    needsPassword: needsPassword ?? this.needsPassword,
    certificateChanged: certificateAccepted
        ? null
        : certificateChanged ?? this.certificateChanged,
    cloudVideo: cloudVideo ?? this.cloudVideo,
    privacyZones: privacyZones ?? this.privacyZones,
  );

  Json toJson() => {
    'id': id,
    'name': name,
    'brand': brand,
    'model': model,
    'firmware': firmware,
    'host': host,
    'status': status.wire,
    'capabilities': capabilities.toJson(),
    'streams': streams.map((s) => s.toJson()).toList(),
    'activity': activity,
    'lastEventAt': formatTimeOrNull(lastEventAt),
    if (needsPassword) 'needsPassword': true,
    if (certificateChanged case final c?) 'certificateChanged': c.toJson(),
    'cloudVideo': ?cloudVideo?.name,
    if (privacyZones.isNotEmpty)
      'privacyZones': [for (final a in privacyZones) a.toJson()],
  };

  @override
  List<Object?> get props => [
    id,
    name,
    brand,
    model,
    firmware,
    host,
    status,
    capabilities,
    streams,
    activity,
    lastEventAt,
    needsPassword,
    certificateChanged,
    cloudVideo,
    privacyZones,
  ];
}

class CameraList extends Equatable {
  const CameraList(this.cameras);

  factory CameraList.fromJson(Json j) =>
      CameraList(asJsonList(j['cameras']).map(Camera.fromJson).toList());

  final List<Camera> cameras;

  Json toJson() => {'cameras': cameras.map((c) => c.toJson()).toList()};

  @override
  List<Object?> get props => [cameras];
}

/// `POST /v1/pair`.
class PairRequest extends Equatable {
  const PairRequest({
    required this.code,
    required this.deviceName,
    required this.platform,
    required this.publicKey,
    this.requests,
    this.tokenHash,
  });

  factory PairRequest.fromJson(Json j) => PairRequest(
    code: j['code'] as String,
    deviceName: j['deviceName'] as String,
    platform: j['platform'] as String,
    publicKey: j['publicKey'] as String,
    requests: j['requests'] as int?,
    tokenHash: j['tokenHash'] as String?,
  );

  final String code;
  final String deviceName;

  /// `android` | `ios` | `web` | `desktop`.
  final String platform;

  /// The device's Ed25519 public key (32 bytes, base64url).
  final String publicKey;

  /// The access requests this app understands (1, ADR 0107): with a
  /// console code on a hub that has an owner, it asks for approval.
  final int? requests;

  /// With [requests]: lowercase hex SHA-256 of a token this phone made, its
  /// device token once approved (the token never travels).
  final String? tokenHash;

  Json toJson() => {
    'code': code,
    'deviceName': deviceName,
    'platform': platform,
    'publicKey': publicKey,
    'requests': ?requests,
    'tokenHash': ?tokenHash,
  };

  @override
  List<Object?> get props => [
    code,
    deviceName,
    platform,
    publicKey,
    requests,
    tokenHash,
  ];
}

/// What `POST /v1/pair` answered: paired at once ([PairResponse]), or an
/// owner or admin must approve ([PairRequested], ADR 0107).
sealed class PairOutcome {
  factory PairOutcome.fromJson(Json j) => j.containsKey('requestId')
      ? PairRequested.fromJson(j)
      : PairResponse.fromJson(j);
}

/// `202` from `POST /v1/pair` (ADR 0107): the phone waits with
/// `GET /v1/pair/requests/{requestId}` and the token it made.
class PairRequested extends Equatable implements PairOutcome {
  const PairRequested({
    required this.requestId,
    required this.expiresAt,
    required this.hub,
  });

  factory PairRequested.fromJson(Json j) => PairRequested(
    requestId: j['requestId'] as String,
    expiresAt: parseTime(j['expiresAt']),
    hub: HubInfo.fromJson(asJson(j['hub'])),
  );

  final String requestId;
  final DateTime expiresAt;
  final HubInfo hub;

  Json toJson() => {
    'requestId': requestId,
    'expiresAt': formatTime(expiresAt),
    'hub': hub.toJson(),
  };

  @override
  List<Object?> get props => [requestId, expiresAt, hub];
}

/// Where an access request stands (ADR 0107).
enum PairRequestState {
  pending,
  approved,
  denied,
  expired,

  /// Its phone gave up (owners and admins hear it).
  cancelled;

  /// Unknown from a newer hub: over, as if it expired.
  static PairRequestState fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => expired);

  bool get closed => this != pending;
}

/// `GET /v1/pair/requests/{id}`, and `pairStatus` away from home.
class PairRequestStatus extends Equatable {
  const PairRequestStatus({required this.state, this.role, this.deviceId});

  factory PairRequestStatus.fromJson(Json j) => PairRequestStatus(
    state: PairRequestState.fromWire(j['state']),
    role: j['role'] == null ? null : HubRole.fromWire(j['role']),
    deviceId: j['deviceId'] as String?,
  );

  final PairRequestState state;

  /// Approved: the role given, and this phone's device id.
  final HubRole? role;
  final String? deviceId;

  Json toJson() => {
    'state': state.name,
    'role': ?role?.name,
    'deviceId': ?deviceId,
  };

  @override
  List<Object?> get props => [state, role, deviceId];
}

/// A pending access request, as owners and admins see it.
class PairRequestInfo extends Equatable {
  const PairRequestInfo({
    required this.id,
    required this.deviceName,
    required this.platform,
    required this.requestedAt,
    required this.expiresAt,
    this.away = false,
  });

  factory PairRequestInfo.fromJson(Json j) => PairRequestInfo(
    id: j['id'] as String,
    deviceName: j['deviceName'] as String,
    platform: j['platform'] as String,
    requestedAt: parseTime(j['requestedAt']),
    expiresAt: parseTime(j['expiresAt']),
    away: j['away'] as bool? ?? false,
  );

  final String id;
  final String deviceName;

  /// `android` | `ios` | `web` | `desktop`.
  final String platform;
  final DateTime requestedAt;
  final DateTime expiresAt;

  /// Asked through the rendezvous, away from the home network.
  final bool away;

  Json toJson() => {
    'id': id,
    'deviceName': deviceName,
    'platform': platform,
    'requestedAt': formatTime(requestedAt),
    'expiresAt': formatTime(expiresAt),
    if (away) 'away': true,
  };

  @override
  List<Object?> get props => [
    id,
    deviceName,
    platform,
    requestedAt,
    expiresAt,
    away,
  ];
}

/// `GET /v1/pair/requests` (owners, admins), oldest first.
class PairRequestList extends Equatable {
  const PairRequestList(this.requests);

  factory PairRequestList.fromJson(Json j) => PairRequestList(
    asJsonList(j['requests']).map(PairRequestInfo.fromJson).toList(),
  );

  final List<PairRequestInfo> requests;

  Json toJson() => {'requests': requests.map((r) => r.toJson()).toList()};

  @override
  List<Object?> get props => [requests];
}

class PairResponse extends Equatable implements PairOutcome {
  const PairResponse({
    required this.deviceId,
    required this.token,
    required this.role,
    required this.hub,
  });

  factory PairResponse.fromJson(Json j) => PairResponse(
    deviceId: j['deviceId'] as String,
    token: j['token'] as String,
    role: HubRole.fromWire(j['role']),
    hub: HubInfo.fromJson(asJson(j['hub'])),
  );

  final String deviceId;
  final String token;
  final HubRole role;
  final HubInfo hub;

  Json toJson() => {
    'deviceId': deviceId,
    'token': token,
    'role': role.name,
    'hub': hub.toJson(),
  };

  @override
  List<Object?> get props => [deviceId, token, role, hub];
}

/// `POST /v1/cameras` (owner).
class AddCameraRequest extends Equatable {
  const AddCameraRequest({
    required this.host,
    required this.username,
    required this.password,
    this.name,
    this.brand,
    this.mainUrl,
    this.subUrl,
    this.channel,
    this.takeOver = false,
    this.preset,
    this.cloudPassword,
    this.makerCloud = false,
    this.makerCode,
    this.country,
    this.matterCode,
    this.oauth,
    this.makerKey,
    this.moved,
  });

  factory AddCameraRequest.fromJson(Json j) => AddCameraRequest(
    host: j['host'] as String,
    username: j['username'] as String,
    password: j['password'] as String,
    name: j['name'] as String?,
    brand: j['brand'] as String?,
    mainUrl: j['mainUrl'] as String?,
    subUrl: j['subUrl'] as String?,
    channel: (j['channel'] as num?)?.toInt(),
    takeOver: j['takeOver'] == true,
    preset: j['preset'] as String?,
    cloudPassword: j['cloudPassword'] as String?,
    makerCloud: j['makerCloud'] == true,
    makerCode: j['makerCode'] as String?,
    country: j['country'] as String?,
    matterCode: j['matterCode'] as String?,
    oauth: j['oauth'] == null ? null : OAuthSignIn.fromJson(asJson(j['oauth'])),
    makerKey: j['makerKey'] == null
        ? null
        : MakerApiKey.fromJson(asJson(j['makerKey'])),
    moved: j['moved'] == null ? null : MovedCamera.fromJson(asJson(j['moved'])),
  );

  /// A plain RTSP camera (any brand): give [mainUrl] (and [subUrl]).
  const AddCameraRequest.rtsp({
    required String this.mainUrl,
    required this.username,
    required this.password,
    this.subUrl,
    this.name,
  }) : host = '',
       brand = 'rtsp',
       channel = null,
       takeOver = false,
       preset = null,
       cloudPassword = null,
       makerCloud = false,
       makerCode = null,
       country = null,
       matterCode = null,
       oauth = null,
       makerKey = null,
       moved = null;

  /// A camera of a brand in the hub's catalog (ADR 0052): the hub fills the
  /// [preset]'s stream addresses for [host] (a recorder's [channel], from
  /// 1). A link preset takes the pasted [mainUrl] instead of [host].
  const AddCameraRequest.preset({
    required String this.preset,
    required this.host,
    required this.username,
    required this.password,
    this.channel,
    this.mainUrl,
    this.name,
    this.cloudPassword,
    this.makerCloud = false,
    this.makerCode,
    this.country,
    this.matterCode,
    this.oauth,
    this.makerKey,
  }) : brand = null,
       subUrl = null,
       takeOver = false,
       moved = null;

  /// Empty for RTSP cameras (taken from the URL).
  final String host;
  final String username;
  final String password;
  final String? name;

  /// `reolink` (default when null) or `rtsp`.
  final String? brand;
  final String? mainUrl;
  final String? subUrl;

  /// One camera of an NVR or Home Hub (0-based). Without it, such a device
  /// answers `choose_channel` with its [DeviceChannels]. With [preset], a
  /// recorder's channel as its own screens number it (from 1).
  final int? channel;

  /// Adds a camera another home claims, after a factory reset
  /// (contracts/homes.md §3): the hub checks the camera accepted its
  /// factory login.
  final bool takeOver;

  /// A brand preset's id from `GET /v1/catalog` (ADR 0052).
  final String? preset;

  /// The owner's password with the camera's maker, which the camera checks
  /// on the home network (Tapo's TP-Link password, ADR 0059).
  final String? cloudPassword;

  /// The owner turned on "Uses the maker's servers to connect" (ADR 0060):
  /// a camera whose keys come from its maker's cloud is refused without it.
  /// [username] and [password] are then the maker account's.
  final bool makerCloud;

  /// The code the maker sent, after `maker_code_needed` (ADR 0060; Ring's
  /// two-step code too, ADR 0061). Never printed.
  final String? makerCode;

  /// The maker account's country, two letters (eufy routes accounts by
  /// it): the phone's region.
  final String? country;

  /// A Matter camera's setup code (ADR 0063): the 11- or 21-digit manual
  /// code or the QR code's `MT:` text, as its other app shows it when it
  /// shares the camera. Never printed or kept.
  final String? matterCode;

  /// Google Nest's sign-in (ADR 0064): [username] is the Device Access
  /// project id, [password] the OAuth client's secret; its client id, the
  /// Pub/Sub subscription and, after `maker_consent_needed`, what the
  /// browser ended on.
  final OAuthSignIn? oauth;

  /// Wyze's sign-in (ADR 0070): the developer API key and its id the
  /// owner made on Wyze's console, beside the account's email and
  /// password. Never printed or kept.
  final MakerApiKey? makerKey;

  /// A camera moving from the hub inside the app ("Move to a hub", ADR
  /// 0018): its id there and what that hub stored of it, which the hub
  /// keeps the camera from without connecting first.
  final MovedCamera? moved;

  /// The same request with the code the maker sent (ADR 0060, 0061).
  AddCameraRequest withMakerCode(String code) => AddCameraRequest(
    host: host,
    username: username,
    password: password,
    name: name,
    brand: brand,
    mainUrl: mainUrl,
    subUrl: subUrl,
    channel: channel,
    takeOver: takeOver,
    preset: preset,
    cloudPassword: cloudPassword,
    makerCloud: makerCloud,
    makerCode: code,
    oauth: oauth,
    country: country,
    makerKey: makerKey,
  );

  /// The same sign-in with what Google's consent page ended on (ADR 0064).
  AddCameraRequest withOAuthCode(String code) => AddCameraRequest(
    host: host,
    username: username,
    password: password,
    name: name,
    brand: brand,
    channel: channel,
    preset: preset,
    oauth: (oauth ?? const OAuthSignIn()).withCode(code),
  );

  /// The same camera again, taking it over after a reset with [username]
  /// and [password] (the factory login: usually `admin` and nothing).
  AddCameraRequest asTakeOver({
    required String username,
    required String password,
  }) => AddCameraRequest(
    host: host,
    username: username,
    password: password,
    name: name,
    brand: brand,
    mainUrl: mainUrl,
    subUrl: subUrl,
    channel: channel,
    takeOver: true,
    preset: preset,
    cloudPassword: cloudPassword,
  );

  /// The same login for one channel of an NVR or Home Hub. [brand] names
  /// the driver when the listing came from a preset that has one (a UniFi
  /// console's cameras, ADR 0056): the channel then goes to it from 0.
  AddCameraRequest forChannel(int channel, {String? name, String? brand}) =>
      AddCameraRequest(
        host: host,
        username: username,
        password: password,
        name: name,
        brand: brand ?? this.brand,
        channel: channel,
        cloudPassword: cloudPassword,
        // The opt-in goes with each channel (Vivint, ADR 0072).
        makerCloud: makerCloud,
        // Google Nest's client goes with each channel; its code was once.
        oauth: oauth?.withoutCode(),
        // Wyze's key too, should its sign-in have to be made again.
        makerKey: makerKey,
      );

  Json toJson() => {
    'host': host,
    'username': username,
    'password': password,
    'name': ?name,
    'brand': ?brand,
    'mainUrl': ?mainUrl,
    'subUrl': ?subUrl,
    'channel': ?channel,
    if (takeOver) 'takeOver': true,
    'preset': ?preset,
    'cloudPassword': ?cloudPassword,
    if (makerCloud) 'makerCloud': true,
    'makerCode': ?makerCode,
    'country': ?country,
    'matterCode': ?matterCode,
    if (oauth != null) 'oauth': oauth!.toJson(),
    if (makerKey != null) 'makerKey': makerKey!.toJson(),
    if (moved != null) 'moved': moved!.toJson(),
  };

  /// Never print the password (nor the maker's code).
  @override
  String toString() =>
      'AddCameraRequest(${preset ?? brand ?? 'reolink'} $host${mainUrl ?? ''}'
      '${channel == null ? '' : ' channel $channel'}, $username, name: $name'
      '${takeOver ? ', takeOver' : ''}'
      '${makerCloud ? ', makerCloud' : ''})';

  @override
  List<Object?> get props => [
    host,
    username,
    password,
    name,
    brand,
    mainUrl,
    subUrl,
    channel,
    takeOver,
    preset,
    cloudPassword,
    makerCloud,
    makerCode,
    country,
    matterCode,
    oauth,
    makerKey,
    moved,
  ];
}

/// [AddCameraRequest.moved]: a camera leaving the hub inside the app.
class MovedCamera extends Equatable {
  const MovedCamera({required this.id, required this.info});

  factory MovedCamera.fromJson(Json j) =>
      MovedCamera(id: j['id'] as String, info: asJson(j['info']));

  /// Its id on the hub inside the app: removed there once it moved.
  final String id;

  /// What that hub stored of it (no password), passed on as it is.
  final Json info;

  Json toJson() => {'id': id, 'info': info};

  @override
  String toString() => 'MovedCamera($id)';

  @override
  List<Object?> get props => [id, info];
}

/// A developer API key the owner made on the maker's own console, and its
/// id (Wyze's, ADR 0070): sent to the hub with the sign-in, which sends it
/// only to the maker's. Never printed or kept.
class MakerApiKey extends Equatable {
  const MakerApiKey({required this.keyId, required this.apiKey});

  factory MakerApiKey.fromJson(Json j) => MakerApiKey(
    keyId: j['keyId'] as String? ?? '',
    apiKey: j['apiKey'] as String? ?? '',
  );

  final String keyId;
  final String apiKey;

  Json toJson() => {'keyId': keyId, 'apiKey': apiKey};

  @override
  String toString() => 'MakerApiKey($keyId)';

  @override
  List<Object?> get props => [keyId, apiKey];
}

/// Google Nest's sign-in (ADR 0064): the owner's own OAuth client (its
/// secret goes as the request's password), where the events come from,
/// and what Google's consent page sent the browser to.
class OAuthSignIn extends Equatable {
  const OAuthSignIn({this.clientId, this.subscription, this.code});

  factory OAuthSignIn.fromJson(Json j) => OAuthSignIn(
    clientId: j['clientId'] as String?,
    subscription: j['subscription'] as String?,
    code: j['code'] as String?,
  );

  /// The OAuth client's id (`….apps.googleusercontent.com`).
  final String? clientId;

  /// `projects/{cloud project}/subscriptions/{name}`.
  final String? subscription;

  /// The address the browser ended on (or the code alone). Used once,
  /// never printed.
  final String? code;

  OAuthSignIn withCode(String code) =>
      OAuthSignIn(clientId: clientId, subscription: subscription, code: code);

  OAuthSignIn withoutCode() =>
      OAuthSignIn(clientId: clientId, subscription: subscription);

  Json toJson() => {
    'clientId': ?clientId,
    'subscription': ?subscription,
    'code': ?code,
  };

  @override
  String toString() =>
      'OAuthSignIn($clientId, $subscription${code == null ? '' : ', code'})';

  @override
  List<Object?> get props => [clientId, subscription, code];
}

/// What kind of device holds several cameras.
enum DeviceKind {
  nvr,
  hub,

  /// The cameras and doorbells of an account in the maker's cloud (Ring,
  /// ADR 0061).
  account;

  static DeviceKind fromWire(Object? v) => switch (v) {
    'hub' => hub,
    'account' => account,
    _ => nvr,
  };
}

/// One camera of an NVR or Home Hub, as the device lists it.
class DeviceChannel extends Equatable {
  const DeviceChannel({
    required this.channel,
    required this.name,
    required this.online,
    required this.added,
    this.model,
    this.capabilities = const CameraCapabilities(),
  });

  factory DeviceChannel.fromJson(Json j) => DeviceChannel(
    channel: (j['channel'] as num).toInt(),
    name: j['name'] as String,
    online: j['online'] as bool? ?? false,
    model: j['model'] as String?,
    added: j['added'] as bool? ?? false,
    capabilities: CameraCapabilities.fromJson(asJson(j['capabilities'])),
  );

  /// 0-based, as the device numbers its channels.
  final int channel;
  final String name;

  /// A camera is connected to this channel and answers.
  final bool online;
  final String? model;

  /// Already one of the hub's cameras.
  final bool added;
  final CameraCapabilities capabilities;

  /// Connected and not on the hub yet.
  bool get addable => online && !added;

  Json toJson() => {
    'channel': channel,
    'name': name,
    'online': online,
    'model': model,
    'added': added,
    'capabilities': capabilities.toJson(),
  };

  @override
  List<Object?> get props => [
    channel,
    name,
    online,
    model,
    added,
    capabilities,
  ];
}

/// An NVR or Home Hub (`choose_channel` on `POST /v1/cameras`): its
/// cameras, to choose from.
class DeviceChannels extends Equatable {
  const DeviceChannels({
    required this.kind,
    required this.name,
    required this.channels,
    this.model,
  });

  factory DeviceChannels.fromJson(Json j) => DeviceChannels(
    kind: DeviceKind.fromWire(j['kind']),
    name: j['name'] as String,
    model: j['model'] as String?,
    channels: asJsonList(j['channels']).map(DeviceChannel.fromJson).toList(),
  );

  final DeviceKind kind;
  final String name;
  final String? model;
  final List<DeviceChannel> channels;

  Json toJson() => {
    'kind': kind.name,
    'name': name,
    'model': model,
    'channels': channels.map((c) => c.toJson()).toList(),
  };

  @override
  List<Object?> get props => [kind, name, model, channels];
}

class DiscoveredDevice extends Equatable {
  const DiscoveredDevice({
    required this.host,
    required this.brand,
    required this.added,
    this.name,
    this.model,
    this.preset,
    this.brandName,
    this.deviceId,
    this.paired,
  });

  factory DiscoveredDevice.fromJson(Json j) => DiscoveredDevice(
    host: j['host'] as String,
    brand: j['brand'] as String,
    name: j['name'] as String?,
    model: j['model'] as String?,
    added: j['added'] as bool? ?? false,
    preset: j['preset'] as String?,
    brandName: j['brandName'] as String?,
    deviceId: j['deviceId'] as String?,
    paired: j['paired'] as bool?,
  );

  final String host;
  final String brand;
  final String? name;
  final String? model;

  /// Already one of the hub's cameras.
  final bool added;

  /// The brand preset it looks like (ADR 0052): picking it opens that
  /// brand's form.
  final String? preset;

  /// That preset's brand (or the name it's sold under), to show.
  final String? brandName;

  /// The device's own id from its discovery (a HomeKit accessory's pairing
  /// id, ADR 0062): sent back as the login's user name.
  final String? deviceId;

  /// A HomeKit accessory with a controller already (Apple Home): it must
  /// be removed from there before the hub can pair with it.
  final bool? paired;

  /// A HomeKit camera (ADR 0062): added with its setup code.
  bool get homekit => brand == 'homekit';

  Json toJson() => {
    'host': host,
    'brand': brand,
    'name': name,
    'model': model,
    'added': added,
    'preset': ?preset,
    'brandName': ?brandName,
    'deviceId': ?deviceId,
    'paired': ?paired,
  };

  @override
  List<Object?> get props => [
    host,
    brand,
    name,
    model,
    added,
    preset,
    brandName,
    deviceId,
    paired,
  ];
}

class DiscoveryResponse extends Equatable {
  const DiscoveryResponse(this.devices);

  factory DiscoveryResponse.fromJson(Json j) => DiscoveryResponse(
    asJsonList(j['devices']).map(DiscoveredDevice.fromJson).toList(),
  );

  final List<DiscoveredDevice> devices;

  Json toJson() => {'devices': devices.map((d) => d.toJson()).toList()};

  @override
  List<Object?> get props => [devices];
}

/// PTZ directions on the wire.
enum PtzDirection {
  left,
  right,
  up,
  down,
  leftUp,
  leftDown,
  rightUp,
  rightDown;

  static PtzDirection? fromWire(Object? v) {
    for (final d in values) {
      if (d.name == v) return d;
    }
    return null;
  }
}

/// `POST /v1/cameras/{id}/ptz`: move / stop / preset.
class PtzRequest extends Equatable {
  const PtzRequest.move(PtzDirection this.direction, {this.speed})
    : action = 'move',
      preset = null;
  const PtzRequest.stop()
    : action = 'stop',
      direction = null,
      speed = null,
      preset = null;
  const PtzRequest.preset(int this.preset)
    : action = 'preset',
      direction = null,
      speed = null;

  /// To the guard position (`capabilities.ptz.guard`; 2026-10-17).
  const PtzRequest.guard()
    : action = 'guard',
      direction = null,
      speed = null,
      preset = null;

  factory PtzRequest.fromJson(Json j) => switch (j['action']) {
    'move' => PtzRequest.move(
      PtzDirection.fromWire(j['direction'])!,
      speed: (j['speed'] as num?)?.toInt(),
    ),
    'preset' => PtzRequest.preset(asInt(j['preset'])),
    'guard' => const PtzRequest.guard(),
    _ => const PtzRequest.stop(),
  };

  final String action;
  final PtzDirection? direction;

  /// 1–64.
  final int? speed;
  final int? preset;

  Json toJson() => {
    'action': action,
    'direction': ?direction?.name,
    'speed': ?speed,
    'preset': ?preset,
  };

  @override
  List<Object?> get props => [action, direction, speed, preset];
}

/// `POST /v1/cameras/{id}/siren`.
class SirenRequest extends Equatable {
  /// Without [durationSeconds], the camera's plays (siren settings).
  const SirenRequest.on({this.durationSeconds}) : on = true;
  const SirenRequest.off() : on = false, durationSeconds = null;

  factory SirenRequest.fromJson(Json j) => j['on'] == true
      ? SirenRequest.on(
          durationSeconds: (j['durationSeconds'] as num?)?.toInt(),
        )
      : const SirenRequest.off();

  final bool on;
  final int? durationSeconds;

  Json toJson() => {'on': on, 'durationSeconds': ?durationSeconds};

  @override
  List<Object?> get props => [on, durationSeconds];
}

/// A camera's floodlight (`GET`/`PUT /v1/cameras/{id}/light`).
class LightState extends Equatable {
  const LightState({required this.on, this.brightness});

  factory LightState.fromJson(Json j) => LightState(
    on: j['on'] as bool? ?? false,
    brightness: (j['brightness'] as num?)?.toInt(),
  );

  final bool on;

  /// 0-100, when the camera can dim it.
  final int? brightness;

  Json toJson() => {'on': on, 'brightness': ?brightness};

  @override
  List<Object?> get props => [on, brightness];
}

/// `PUT /v1/cameras/{id}/light` request; brightness unchanged when null.
class LightRequest extends Equatable {
  const LightRequest({required this.on, this.brightness});

  factory LightRequest.fromJson(Json j) => LightRequest(
    on: j['on'] as bool? ?? false,
    brightness: (j['brightness'] as num?)?.toInt(),
  );

  final bool on;
  final int? brightness;

  Json toJson() => {'on': on, 'brightness': ?brightness};

  @override
  List<Object?> get props => [on, brightness];
}

/// `PUT /v1/cameras/{id}/privacy` request.
class PrivacyRequest extends Equatable {
  const PrivacyRequest({required this.on});

  factory PrivacyRequest.fromJson(Json j) =>
      PrivacyRequest(on: j['on'] as bool? ?? false);

  final bool on;

  Json toJson() => {'on': on};

  @override
  List<Object?> get props => [on];
}

/// `POST /v1/cameras/{id}/live` request: a complete (non-trickle) offer.
class LiveOffer extends Equatable {
  const LiveOffer({required this.stream, required this.sdp});

  factory LiveOffer.fromJson(Json j) =>
      LiveOffer(stream: j['stream'] as String, sdp: j['sdp'] as String);

  /// `sub` or `main`.
  final String stream;
  final String sdp;

  Json toJson() => {'stream': stream, 'sdp': sdp};

  @override
  List<Object?> get props => [stream, sdp];
}

class LiveAnswer extends Equatable {
  const LiveAnswer({
    required this.sessionId,
    required this.sdp,
    this.stream,
    this.codec,
  });

  factory LiveAnswer.fromJson(Json j) => LiveAnswer(
    sessionId: j['sessionId'] as String,
    sdp: j['sdp'] as String,
    stream: j['stream'] as String?,
    codec: j['codec'] as String?,
  );

  final String sessionId;
  final String sdp;

  /// The stream the hub serves (`main` or `sub`): the one asked for, or
  /// another the phone can play (ADR 0049). Older hubs leave it out.
  final String? stream;

  /// Its video codec, `h264` or `h265`. Older hubs leave it out.
  final String? codec;

  Json toJson() => {
    'sessionId': sessionId,
    'sdp': sdp,
    'stream': ?stream,
    'codec': ?codec,
  };

  @override
  List<Object?> get props => [sessionId, sdp, stream, codec];
}

/// A detection event (`Event` in the contract).
class HubEvent extends Equatable {
  const HubEvent({
    required this.id,
    required this.cameraId,
    required this.kind,
    required this.startedAt,
    required this.hasSnapshot,
    this.endedAt,
    this.hasClip = false,
    this.clipId,
    this.ai,
  });

  factory HubEvent.fromJson(Json j) => HubEvent(
    id: j['id'] as String,
    cameraId: j['cameraId'] as String,
    kind: j['kind'] as String,
    startedAt: parseTime(j['startedAt']),
    endedAt: parseTimeOrNull(j['endedAt']),
    hasSnapshot: j['hasSnapshot'] as bool? ?? false,
    hasClip: j['hasClip'] as bool? ?? false,
    clipId: j['clipId'] as String?,
    ai: j['ai'] == null ? null : EventAi.fromJson(asJson(j['ai'])),
  );

  final String id;
  final String cameraId;

  /// One of the camera's detections ([Detection]).
  final String kind;
  final DateTime startedAt;

  /// Null while ongoing.
  final DateTime? endedAt;
  final bool hasSnapshot;

  /// A video clip exists (`GET /v1/events/{id}/clip`; may still grow
  /// while ongoing).
  final bool hasClip;

  /// The clip this event belongs to (`GET /v1/clips/{id}`), or null.
  final String? clipId;

  /// What the hub's local AI found in its picture (ADR 0113), or null.
  final EventAi? ai;

  /// The AI's word for what this event saw ("dog"), or null.
  String? get aiLabel => ai?.labelFor(kind);

  HubEvent withoutClip() => HubEvent(
    id: id,
    cameraId: cameraId,
    kind: kind,
    startedAt: startedAt,
    endedAt: endedAt,
    hasSnapshot: hasSnapshot,
    ai: ai,
  );

  bool get ongoing => endedAt == null;

  Duration? get duration => endedAt?.difference(startedAt);

  Json toJson() => {
    'id': id,
    'cameraId': cameraId,
    'kind': kind,
    'startedAt': formatTime(startedAt),
    'endedAt': formatTimeOrNull(endedAt),
    'hasSnapshot': hasSnapshot,
    'hasClip': hasClip,
    'clipId': clipId,
    'ai': ?ai?.toJson(),
  };

  @override
  List<Object?> get props => [
    id,
    cameraId,
    kind,
    startedAt,
    endedAt,
    hasSnapshot,
    hasClip,
    clipId,
    ai,
  ];
}

/// `GET /v1/events` page, newest first.
class EventPage extends Equatable {
  const EventPage({required this.events, this.nextBefore});

  factory EventPage.fromJson(Json j) => EventPage(
    events: asJsonList(j['events']).map(HubEvent.fromJson).toList(),
    nextBefore: j['nextBefore'] as String?,
  );

  final List<HubEvent> events;

  /// Pass as `before` for the next page; null on the last page.
  final String? nextBefore;

  Json toJson() => {
    'events': events.map((e) => e.toJson()).toList(),
    'nextBefore': nextBefore,
  };

  @override
  List<Object?> get props => [events, nextBefore];
}

/// Home / Away (`Mode` in the contract).
class ModeState extends Equatable {
  const ModeState({required this.mode, required this.since, this.changedBy});

  factory ModeState.fromJson(Json j) => ModeState(
    mode: HubMode.fromWire(j['mode']),
    since: parseTime(j['since']),
    changedBy: j['changedBy'] as String?,
  );

  final HubMode mode;
  final DateTime since;
  final String? changedBy;

  Json toJson() => {
    'mode': mode.name,
    'since': formatTime(since),
    'changedBy': changedBy,
  };

  @override
  List<Object?> get props => [mode, since, changedBy];
}

/// `PUT /v1/mode`.
class ModeRequest extends Equatable {
  const ModeRequest(this.mode);

  factory ModeRequest.fromJson(Json j) =>
      ModeRequest(HubMode.fromWire(j['mode']));

  final HubMode mode;

  Json toJson() => {'mode': mode.name};

  @override
  List<Object?> get props => [mode];
}

/// Days of a schedule rule, Monday first (ISO order, like the hub).
enum Weekday {
  mon,
  tue,
  wed,
  thu,
  fri,
  sat,
  sun;

  static Weekday fromWire(Object? v) =>
      values.firstWhere((d) => d.name == v, orElse: () => mon);

  /// Dart's `DateTime.weekday` (1 = Monday).
  int get isoNumber => index + 1;
}

/// A schedule rule: [mode] from [start] to [end] (`HH:MM`, hub time zone) on
/// [days]. An end before the start runs past midnight.
class ScheduleRule extends Equatable {
  const ScheduleRule({
    required this.days,
    required this.start,
    required this.end,
    required this.mode,
  });

  factory ScheduleRule.fromJson(Json j) => ScheduleRule(
    days: asStrings(j['days']).map(Weekday.fromWire).toList(),
    start: j['start'] as String,
    end: j['end'] as String,
    mode: HubMode.fromWire(j['mode']),
  );

  final List<Weekday> days;
  final String start;
  final String end;
  final HubMode mode;

  ScheduleRule copyWith({
    List<Weekday>? days,
    String? start,
    String? end,
    HubMode? mode,
  }) => ScheduleRule(
    days: days ?? this.days,
    start: start ?? this.start,
    end: end ?? this.end,
    mode: mode ?? this.mode,
  );

  Json toJson() => {
    'days': days.map((d) => d.name).toList(),
    'start': start,
    'end': end,
    'mode': mode.name,
  };

  @override
  List<Object?> get props => [days, start, end, mode];
}

/// Automatic Home/Away (`ModeAutomation` in the contract).
class ModeAutomation extends Equatable {
  const ModeAutomation({
    this.presence = false,
    this.schedule = const [],
    this.timeZone = 'UTC',
  });

  factory ModeAutomation.fromJson(Json j) => ModeAutomation(
    presence: j['presence'] as bool? ?? false,
    schedule: asJsonList(j['schedule']).map(ScheduleRule.fromJson).toList(),
    timeZone: j['timeZone'] as String? ?? 'UTC',
  );

  /// Away when every sharing phone has left, Home when one is back.
  final bool presence;
  final List<ScheduleRule> schedule;

  /// IANA name the schedule's times are in.
  final String timeZone;

  ModeAutomation copyWith({
    bool? presence,
    List<ScheduleRule>? schedule,
    String? timeZone,
  }) => ModeAutomation(
    presence: presence ?? this.presence,
    schedule: schedule ?? this.schedule,
    timeZone: timeZone ?? this.timeZone,
  );

  Json toJson() => {
    'presence': presence,
    'schedule': schedule.map((r) => r.toJson()).toList(),
    'timeZone': timeZone,
  };

  @override
  List<Object?> get props => [presence, schedule, timeZone];
}

/// `PUT /v1/devices/current/presence`.
class PresenceRequest extends Equatable {
  const PresenceRequest({required this.home});

  factory PresenceRequest.fromJson(Json j) =>
      PresenceRequest(home: j['home'] as bool);

  final bool home;

  Json toJson() => {'home': home};

  @override
  List<Object?> get props => [home];
}

/// Where a phone that shares its presence last said it was.
class DevicePresence extends Equatable {
  const DevicePresence({required this.home, required this.at});

  factory DevicePresence.fromJson(Json j) =>
      DevicePresence(home: j['home'] as bool, at: parseTime(j['at']));

  final bool home;
  final DateTime at;

  Json toJson() => {'home': home, 'at': formatTime(at)};

  @override
  List<Object?> get props => [home, at];
}

/// A paired phone (`Device` in the contract).
class Device extends Equatable {
  const Device({
    required this.id,
    required this.name,
    required this.platform,
    required this.role,
    required this.pairedAt,
    this.lastSeenAt,
    this.current = false,
    this.presence,
    this.scope = Scope.everything,
    this.guest,
    this.access = AccessState.active,
    this.accessFrom,
    this.permissions = DevicePermissions.full,
    this.watching = const [],
    this.cameraPermissions = const {},
  });

  factory Device.fromJson(Json j) => Device(
    id: j['id'] as String,
    name: j['name'] as String,
    platform: j['platform'] as String,
    role: HubRole.fromWire(j['role']),
    pairedAt: parseTime(j['pairedAt']),
    lastSeenAt: parseTimeOrNull(j['lastSeenAt']),
    current: j['current'] as bool? ?? false,
    presence: j['presence'] == null
        ? null
        : DevicePresence.fromJson(asJson(j['presence'])),
    scope: j['scope'] == null
        ? Scope.everything
        : Scope.fromJson(asJson(j['scope'])),
    guest: j['guest'] == null ? null : GuestAccess.fromJson(asJson(j['guest'])),
    access: AccessState.fromWire(j['access']),
    accessFrom: parseTimeOrNull(j['accessFrom']),
    permissions: j['permissions'] == null
        ? DevicePermissions.full
        : DevicePermissions.fromJson(asJson(j['permissions'])),
    watching: asStrings(j['watching']),
    cameraPermissions: cameraPermissionsFromJson(j['cameraPermissions']),
  );

  final String id;
  final String name;
  final String platform;
  final HubRole role;
  final DateTime pairedAt;
  final DateTime? lastSeenAt;

  /// The device making the request.
  final bool current;

  /// Only for phones that share their presence for Home/Away.
  final DevicePresence? presence;

  /// Which cameras the role applies to (everything for owners and admins).
  final Scope scope;

  /// Guests only: the end date and set hours.
  final GuestAccess? guest;

  /// Whether it can use its cameras right now.
  final AccessState access;

  /// Outside a guest's hours: when they next start.
  final DateTime? accessFrom;

  // ---- share device v2 (2026-10-17, ADR 0042)
  /// Live view and history (both for owners and admins).
  final DevicePermissions permissions;

  /// The cameras it watches live right now.
  final List<String> watching;

  // ---- per-camera permissions (2026-10-18, ADR 0046)
  /// The cameras whose live view or history differ from [permissions]
  /// (none for owners and admins).
  final Map<String, DevicePermissions> cameraPermissions;

  /// What it may do with [cameraId]: that camera's own, else [permissions].
  DevicePermissions permissionsOn(String cameraId) => role.manages
      ? DevicePermissions.full
      : cameraPermissions[cameraId] ?? permissions;

  Device copyWith({
    String? name,
    HubRole? role,
    Scope? scope,
    GuestAccess? guest,
    bool clearGuest = false,
    DevicePermissions? permissions,
    List<String>? watching,
    Map<String, DevicePermissions>? cameraPermissions,
  }) => Device(
    id: id,
    name: name ?? this.name,
    platform: platform,
    role: role ?? this.role,
    pairedAt: pairedAt,
    lastSeenAt: lastSeenAt,
    current: current,
    presence: presence,
    scope: scope ?? this.scope,
    guest: clearGuest ? null : guest ?? this.guest,
    access: access,
    accessFrom: accessFrom,
    permissions: permissions ?? this.permissions,
    watching: watching ?? this.watching,
    cameraPermissions: cameraPermissions ?? this.cameraPermissions,
  );

  Json toJson() => {
    'id': id,
    'name': name,
    'platform': platform,
    'role': role.name,
    'pairedAt': formatTime(pairedAt),
    'lastSeenAt': formatTimeOrNull(lastSeenAt),
    'current': current,
    if (presence != null) 'presence': presence!.toJson(),
    'scope': scope.toJson(),
    if (guest != null) 'guest': guest!.toJson(),
    'access': access.wire,
    if (accessFrom != null) 'accessFrom': formatTime(accessFrom!),
    if (!permissions.isFull) 'permissions': permissions.toJson(),
    if (watching.isNotEmpty) 'watching': watching,
    if (cameraPermissions.isNotEmpty)
      'cameraPermissions': cameraPermissionsToJson(cameraPermissions),
  };

  @override
  List<Object?> get props => [
    id,
    name,
    platform,
    role,
    pairedAt,
    lastSeenAt,
    current,
    presence,
    scope,
    guest,
    access,
    accessFrom,
    permissions,
    watching,
    cameraPermissions,
  ];
}

/// `cameraPermissions` (ADR 0046): camera id → live view and history, for
/// the cameras that differ from the device's `permissions`. Absent: none.
Map<String, DevicePermissions> cameraPermissionsFromJson(Object? j) => j == null
    ? const {}
    : {
        for (final e in asJson(j).entries)
          e.key: DevicePermissions.fromJson(asJson(e.value)),
      };

Json cameraPermissionsToJson(Map<String, DevicePermissions> m) => {
  for (final e in m.entries) e.key: e.value.toJson(),
};

/// What a member, viewer or guest may do with its cameras (ADR 0042): watch
/// them live, look back at their history. Owners and admins always have
/// both; at least one is on. Left out of the JSON when both are.
class DevicePermissions extends Equatable {
  const DevicePermissions({this.live = true, this.history = true});

  factory DevicePermissions.fromJson(Json j) => DevicePermissions(
    live: j['live'] as bool? ?? true,
    history: j['history'] as bool? ?? true,
  );

  static const full = DevicePermissions();

  final bool live;
  final bool history;

  bool get isFull => live && history;

  /// Neither: the hub refuses it.
  bool get isNone => !live && !history;

  DevicePermissions copyWith({bool? live, bool? history}) => DevicePermissions(
    live: live ?? this.live,
    history: history ?? this.history,
  );

  Json toJson() => {'live': live, 'history': history};

  @override
  List<Object?> get props => [live, history];
}

class DeviceList extends Equatable {
  const DeviceList(this.devices);

  factory DeviceList.fromJson(Json j) =>
      DeviceList(asJsonList(j['devices']).map(Device.fromJson).toList());

  final List<Device> devices;

  Json toJson() => {'devices': devices.map((d) => d.toJson()).toList()};

  @override
  List<Object?> get props => [devices];
}

/// Which cameras a role applies to: every camera, or some groups (and the
/// cameras added to them later) plus some cameras.
class Scope extends Equatable {
  const Scope({
    required this.all,
    this.groups = const [],
    this.cameras = const [],
  });

  factory Scope.fromJson(Json j) => Scope(
    all: j['all'] as bool? ?? false,
    groups: asStrings(j['groups']),
    cameras: asStrings(j['cameras']),
  );

  static const everything = Scope(all: true);

  final bool all;
  final List<String> groups;
  final List<String> cameras;

  /// Nothing picked: the person would see no camera.
  bool get isEmpty => !all && groups.isEmpty && cameras.isEmpty;

  /// Whether [cameraId] is in it, given the hub's [groupList].
  bool sees(String cameraId, List<Group> groupList) =>
      all ||
      cameras.contains(cameraId) ||
      groupList.any(
        (g) => groups.contains(g.id) && g.cameraIds.contains(cameraId),
      );

  Json toJson() => {'all': all, 'groups': groups, 'cameras': cameras};

  @override
  List<Object?> get props => [all, groups, cameras];
}

/// When a guest's set hours are: local [start]–[end] on [days] in
/// [timeZone]. An end before the start runs past midnight.
class GuestHours extends Equatable {
  const GuestHours({
    required this.days,
    required this.start,
    required this.end,
    required this.timeZone,
  });

  factory GuestHours.fromJson(Json j) => GuestHours(
    days: asStrings(j['days']).map(Weekday.fromWire).toList(),
    start: j['start'] as String,
    end: j['end'] as String,
    timeZone: j['timeZone'] as String,
  );

  /// New quiet hours: every night, 22:00 to 07:00.
  const GuestHours.nights(this.timeZone)
    : days = Weekday.values,
      start = '22:00',
      end = '07:00';

  final List<Weekday> days;
  final String start;
  final String end;
  final String timeZone;

  GuestHours copyWith({
    List<Weekday>? days,
    String? start,
    String? end,
    String? timeZone,
  }) => GuestHours(
    days: days ?? this.days,
    start: start ?? this.start,
    end: end ?? this.end,
    timeZone: timeZone ?? this.timeZone,
  );

  Json toJson() => {
    'days': days.map((d) => d.name).toList(),
    'start': start,
    'end': end,
    'timeZone': timeZone,
  };

  @override
  List<Object?> get props => [days, start, end, timeZone];
}

/// A guest: until [until], and only during [hours] when set.
class GuestAccess extends Equatable {
  const GuestAccess({required this.until, this.hours});

  factory GuestAccess.fromJson(Json j) => GuestAccess(
    until: parseTime(j['until']),
    hours: j['hours'] == null ? null : GuestHours.fromJson(asJson(j['hours'])),
  );

  final DateTime until;
  final GuestHours? hours;

  GuestAccess copyWith({
    DateTime? until,
    GuestHours? hours,
    bool clearHours = false,
  }) => GuestAccess(
    until: until ?? this.until,
    hours: clearHours ? null : hours ?? this.hours,
  );

  Json toJson() => {
    'until': formatTime(until),
    if (hours != null) 'hours': hours!.toJson(),
  };

  @override
  List<Object?> get props => [until, hours];
}

/// Whether a device can use its cameras right now.
enum AccessState {
  active('active'),
  outsideHours('outsideHours');

  AccessState(this.wire);
  final String wire;

  static AccessState fromWire(Object? v) =>
      v == 'outsideHours' ? outsideHours : active;
}

/// `PATCH /v1/devices/{id}`: absent fields stay as they are.
class DeviceAccessPatch extends Equatable {
  const DeviceAccessPatch({
    this.role,
    this.scope,
    this.guest,
    this.permissions,
    this.cameraPermissions,
  });

  factory DeviceAccessPatch.fromJson(Json j) => DeviceAccessPatch(
    role: j['role'] == null ? null : HubRole.fromWire(j['role']),
    scope: j['scope'] == null ? null : Scope.fromJson(asJson(j['scope'])),
    guest: j['guest'] == null ? null : GuestAccess.fromJson(asJson(j['guest'])),
    permissions: j['permissions'] == null
        ? null
        : DevicePermissions.fromJson(asJson(j['permissions'])),
    cameraPermissions: j['cameraPermissions'] == null
        ? null
        : cameraPermissionsFromJson(j['cameraPermissions']),
  );

  final HubRole? role;
  final Scope? scope;
  final GuestAccess? guest;

  /// Live view and history (ignored for owners and admins). Without
  /// [cameraPermissions], for every camera.
  final DevicePermissions? permissions;

  /// Each camera's own (ADR 0046): replaces them all.
  final Map<String, DevicePermissions>? cameraPermissions;

  Json toJson() => {
    if (role != null) 'role': role!.name,
    if (scope != null) 'scope': scope!.toJson(),
    if (guest != null) 'guest': guest!.toJson(),
    if (permissions != null) 'permissions': permissions!.toJson(),
    if (cameraPermissions != null)
      'cameraPermissions': cameraPermissionsToJson(cameraPermissions!),
  };

  @override
  List<Object?> get props => [
    role,
    scope,
    guest,
    permissions,
    cameraPermissions,
  ];
}

/// `POST /v1/invites`: a one-time link that gives a role and a scope.
class InviteRequest extends Equatable {
  const InviteRequest({
    required this.role,
    this.scope = Scope.everything,
    this.guest,
    this.expiresInMinutes,
    this.permissions = DevicePermissions.full,
    this.cameraPermissions = const {},
  });

  factory InviteRequest.fromJson(Json j) => InviteRequest(
    role: HubRole.fromWire(j['role']),
    scope: j['scope'] == null
        ? Scope.everything
        : Scope.fromJson(asJson(j['scope'])),
    guest: j['guest'] == null ? null : GuestAccess.fromJson(asJson(j['guest'])),
    expiresInMinutes: j['expiresInMinutes'] as int?,
    permissions: j['permissions'] == null
        ? DevicePermissions.full
        : DevicePermissions.fromJson(asJson(j['permissions'])),
    cameraPermissions: cameraPermissionsFromJson(j['cameraPermissions']),
  );

  final HubRole role;
  final Scope scope;

  /// Required for guests.
  final GuestAccess? guest;

  /// 10–10080; the hub uses 1440 (a day) when absent.
  final int? expiresInMinutes;

  /// Live view and history for the new device (left out when both).
  final DevicePermissions permissions;

  /// The cameras that differ from [permissions] (ADR 0046; left out when
  /// none).
  final Map<String, DevicePermissions> cameraPermissions;

  Json toJson() => {
    'role': role.name,
    'scope': scope.toJson(),
    if (guest != null) 'guest': guest!.toJson(),
    if (expiresInMinutes != null) 'expiresInMinutes': expiresInMinutes,
    if (!permissions.isFull) 'permissions': permissions.toJson(),
    if (cameraPermissions.isNotEmpty)
      'cameraPermissions': cameraPermissionsToJson(cameraPermissions),
  };

  @override
  List<Object?> get props => [
    role,
    scope,
    guest,
    expiresInMinutes,
    permissions,
    cameraPermissions,
  ];
}

/// `POST /v1/invites` and `/v1/pairing-codes`: a link to show as a QR code.
class PairingCode extends Equatable {
  const PairingCode({required this.uri, required this.expiresAt});

  factory PairingCode.fromJson(Json j) => PairingCode(
    uri: j['uri'] as String,
    expiresAt: parseTime(j['expiresAt']),
  );

  final String uri;
  final DateTime expiresAt;

  Json toJson() => {'uri': uri, 'expiresAt': formatTime(expiresAt)};

  @override
  List<Object?> get props => [uri, expiresAt];
}

/// A named set of cameras, a section of the grid (ADR 0009). A camera can
/// be in several.
class Group extends Equatable {
  const Group({
    required this.id,
    required this.name,
    this.cameraIds = const [],
  });

  factory Group.fromJson(Json j) => Group(
    id: j['id'] as String,
    name: j['name'] as String,
    cameraIds: asStrings(j['cameraIds']),
  );

  final String id;
  final String name;
  final List<String> cameraIds;

  Group copyWith({String? name, List<String>? cameraIds}) => Group(
    id: id,
    name: name ?? this.name,
    cameraIds: cameraIds ?? this.cameraIds,
  );

  Json toJson() => {'id': id, 'name': name, 'cameraIds': cameraIds};

  @override
  List<Object?> get props => [id, name, cameraIds];
}

/// In the owner's order.
class GroupList extends Equatable {
  const GroupList(this.groups);

  factory GroupList.fromJson(Json j) =>
      GroupList(asJsonList(j['groups']).map(Group.fromJson).toList());

  final List<Group> groups;

  Json toJson() => {'groups': groups.map((g) => g.toJson()).toList()};

  @override
  List<Object?> get props => [groups];
}

/// `POST /v1/groups` and `PUT /v1/groups/{id}`.
class GroupRequest extends Equatable {
  const GroupRequest({required this.name, this.cameraIds = const []});

  factory GroupRequest.fromJson(Json j) => GroupRequest(
    name: j['name'] as String,
    cameraIds: asStrings(j['cameraIds']),
  );

  final String name;
  final List<String> cameraIds;

  Json toJson() => {'name': name, 'cameraIds': cameraIds};

  @override
  List<Object?> get props => [name, cameraIds];
}

/// `PUT /v1/groups/order`: every group id, in the new order.
class GroupOrder extends Equatable {
  const GroupOrder(this.ids);

  factory GroupOrder.fromJson(Json j) => GroupOrder(asStrings(j['ids']));

  final List<String> ids;

  Json toJson() => {'ids': ids};

  @override
  List<Object?> get props => [ids];
}

/// One camera's alerts on this device: the kinds that alert at Home and in
/// Away, and until when it's snoozed (contracts/hub-api.md → `cameras`).
class CameraAlerts extends Equatable {
  const CameraAlerts({
    this.home = const {},
    this.away = const {},
    this.snoozedUntil,
  });

  factory CameraAlerts.fromJson(Json j) => CameraAlerts(
    home: _kinds(j['home']),
    away: _kinds(j['away']),
    snoozedUntil: j['snoozedUntil'] == null
        ? null
        : parseTime(j['snoozedUntil']),
  );

  static Map<String, bool> _kinds(Object? v) => {
    for (final e in asJson(v ?? const <String, Object?>{}).entries)
      if (e.value case final bool on) e.key: on,
  };

  /// Detection kinds ([Detection]) and whether each alerts.
  final Map<String, bool> home;
  final Map<String, bool> away;

  /// Nothing but rings until then.
  final DateTime? snoozedUntil;

  Map<String, bool> of(HubMode mode) => mode == HubMode.away ? away : home;

  bool alerts(String kind, HubMode mode) => of(mode)[kind] ?? false;

  bool snoozedAt(DateTime now) => snoozedUntil?.isAfter(now) ?? false;

  CameraAlerts withKind(String kind, HubMode mode, {required bool on}) =>
      CameraAlerts(
        home: mode == HubMode.home ? {...home, kind: on} : home,
        away: mode == HubMode.away ? {...away, kind: on} : away,
        snoozedUntil: snoozedUntil,
      );

  CameraAlerts withSnooze(DateTime? until) =>
      CameraAlerts(home: home, away: away, snoozedUntil: until);

  Json toJson() => {
    'home': home,
    'away': away,
    'snoozedUntil': ?snoozedUntil?.toUtc().toIso8601String(),
  };

  @override
  List<Object?> get props => [home, away, snoozedUntil];
}

/// `GET/PUT /v1/devices/current/notifications`: what this device hears
/// about. [cameras] says it per camera, mode and kind; an older hub has only
/// the lists ([mutedKinds] and the rest), which `core/alerts/` reads and
/// writes as the same thing.
class NotificationSettings extends Equatable {
  const NotificationSettings({
    this.cameras,
    this.mutedKinds = const [],
    this.mutedCameras = const [],
    this.homeCameras = const [],
    this.cameraMutedKinds = const {},
    this.quietHours,
    this.pictures = true,
  });

  factory NotificationSettings.fromJson(Json j) => NotificationSettings(
    cameras: j['cameras'] == null
        ? null
        : {
            for (final e in asJson(j['cameras']).entries)
              e.key: CameraAlerts.fromJson(asJson(e.value)),
          },
    mutedKinds: asStrings(j['mutedKinds']),
    mutedCameras: asStrings(j['mutedCameras']),
    homeCameras: asStrings(j['homeCameras']),
    cameraMutedKinds: {
      for (final e in asJson(
        j['cameraMutedKinds'] ?? const <String, Object?>{},
      ).entries)
        e.key: asStrings(e.value),
    },
    quietHours: j['quietHours'] == null
        ? null
        : GuestHours.fromJson(asJson(j['quietHours'])),
    pictures: j['pictures'] as bool? ?? true,
  );

  /// Every camera this device sees, by id, defaults already worked out by
  /// the hub. Null: a hub older than this, which has only the lists below.
  final Map<String, CameraAlerts>? cameras;

  /// An older hub's kinds with no alert, on every camera.
  final List<String> mutedKinds;

  /// An older hub's cameras with no alert.
  final List<String> mutedCameras;

  /// An older hub's cameras that alert at Home as in Away.
  final List<String> homeCameras;

  /// An older hub's kinds muted on one camera, on top of [mutedKinds].
  final Map<String, List<String>> cameraMutedKinds;

  /// No alerts then; the same shape as a guest's hours.
  final GuestHours? quietHours;

  /// A picture with each alert, sealed through the hub's helper (ADR 0019).
  final bool pictures;

  NotificationSettings copyWith({
    Map<String, CameraAlerts>? cameras,
    List<String>? mutedKinds,
    List<String>? mutedCameras,
    List<String>? homeCameras,
    Map<String, List<String>>? cameraMutedKinds,
    GuestHours? quietHours,
    bool clearQuietHours = false,
    bool? pictures,
  }) => NotificationSettings(
    cameras: cameras ?? this.cameras,
    mutedKinds: mutedKinds ?? this.mutedKinds,
    mutedCameras: mutedCameras ?? this.mutedCameras,
    homeCameras: homeCameras ?? this.homeCameras,
    cameraMutedKinds: cameraMutedKinds ?? this.cameraMutedKinds,
    quietHours: clearQuietHours ? null : quietHours ?? this.quietHours,
    pictures: pictures ?? this.pictures,
  );

  /// A save names only the cameras it changes in [cameras]: the hub keeps
  /// the others (a snooze from a notification isn't undone by a page opened
  /// before it), and doesn't read the lists beside them.
  Json toJson() => {
    if (cameras case final cameras?)
      'cameras': {for (final e in cameras.entries) e.key: e.value.toJson()},
    'mutedKinds': mutedKinds,
    'mutedCameras': mutedCameras,
    if (homeCameras.isNotEmpty) 'homeCameras': homeCameras,
    if (cameraMutedKinds.isNotEmpty) 'cameraMutedKinds': cameraMutedKinds,
    'quietHours': ?quietHours?.toJson(),
    'pictures': pictures,
  };

  @override
  List<Object?> get props => [
    cameras,
    mutedKinds,
    mutedCameras,
    homeCameras,
    cameraMutedKinds,
    quietHours,
    pictures,
  ];
}

/// `POST /v1/devices/current/notifications/snooze`: holds a camera's alerts
/// on this device for [minutes]; 0 ends it.
class SnoozeRequest extends Equatable {
  const SnoozeRequest({required this.cameraId, required this.minutes});

  factory SnoozeRequest.fromJson(Json j) => SnoozeRequest(
    cameraId: j['cameraId'] as String,
    minutes: (j['minutes'] as num).toInt(),
  );

  final String cameraId;
  final int minutes;

  Json toJson() => {'cameraId': cameraId, 'minutes': minutes};

  @override
  List<Object?> get props => [cameraId, minutes];
}

/// `PUT /v1/devices/current/push`; `provider: null` stops pushes.
class PushRegistration extends Equatable {
  const PushRegistration({
    this.provider,
    this.token,
    this.publicKey,
    this.webPush,
  });

  factory PushRegistration.fromJson(Json j) => PushRegistration(
    provider: j['provider'] as String?,
    token: j['token'] as String?,
    publicKey: j['publicKey'] as String?,
    webPush: j['webPush'] == null
        ? null
        : WebPushKeys.fromJson(asJson(j['webPush'])),
  );

  /// `fcm` | `apns` | `unifiedpush`, or null to unregister.
  final String? provider;

  /// The FCM token, or the UnifiedPush distributor's endpoint URL.
  final String? token;
  final String? publicKey;

  /// UnifiedPush only: the keys the hub encrypts Web Push to.
  final WebPushKeys? webPush;

  Json toJson() => provider == null
      ? {'provider': null}
      : {
          'provider': provider,
          'token': token,
          'publicKey': publicKey,
          'webPush': ?webPush?.toJson(),
        };

  @override
  List<Object?> get props => [provider, token, publicKey, webPush];

  @override
  String toString() => 'PushRegistration($provider)';
}

/// RFC 8291 keys (base64url): P-256 public key and authentication secret.
class WebPushKeys extends Equatable {
  const WebPushKeys({required this.p256dh, required this.auth});

  factory WebPushKeys.fromJson(Json j) =>
      WebPushKeys(p256dh: j['p256dh'] as String, auth: j['auth'] as String);

  final String p256dh;
  final String auth;

  Json toJson() => {'p256dh': p256dh, 'auth': auth};

  @override
  List<Object?> get props => [p256dh, auth];

  @override
  String toString() => 'WebPushKeys(<redacted>)';
}

/// `{"error":{"code","message"}}` on every non-2xx response.
class ErrorBody extends Equatable {
  const ErrorBody({
    required this.code,
    required this.message,
    this.device,
    this.claim,
    this.needsKey,
    this.makerCode,
    this.consent,
  });

  factory ErrorBody.fromJson(Json j) {
    final e = asJson(j['error']);
    final details = e['details'];
    return ErrorBody(
      code: e['code'] as String? ?? 'unknown',
      message: e['message'] as String? ?? '',
      device: e['device'] == null
          ? null
          : DeviceChannels.fromJson(asJson(e['device'])),
      claim: e['claim'] == null
          ? null
          : ClaimDetail.fromJson(asJson(e['claim'])),
      needsKey:
          e['code'] == NeedsKey.code &&
              details is Map &&
              details['keyId'] is String
          ? NeedsKey.fromJson(asJson(details))
          : null,
      makerCode:
          e['code'] == MakerCodeNeeded.code &&
              details is Map &&
              details['sentTo'] is String
          ? MakerCodeNeeded.fromJson(asJson(details))
          : null,
      consent:
          e['code'] == MakerConsentNeeded.code &&
              details is Map &&
              details['url'] is String
          ? MakerConsentNeeded.fromJson(asJson(details))
          : null,
    );
  }

  final String code;
  final String message;

  /// `choose_channel`: the NVR's or Home Hub's cameras.
  final DeviceChannels? device;

  /// `claimed`: another home claims the camera (contracts/homes.md §3).
  final ClaimDetail? claim;

  /// `needs_key`: the key a cloud clip was sealed with (ADR 0035).
  final NeedsKey? needsKey;

  /// `maker_code_needed`: where the maker sent its code (ADR 0060; Ring's
  /// two-step sign-in too, ADR 0061).
  final MakerCodeNeeded? makerCode;

  /// `maker_consent_needed`: the maker's consent page (Google Nest, ADR
  /// 0064).
  final MakerConsentNeeded? consent;

  /// What the app keeps in `AppFailure.detail`.
  Object? get detail => device ?? claim ?? needsKey ?? makerCode ?? consent;

  Json toJson() => {
    'error': {
      'code': code,
      'message': message,
      if (device != null) 'device': device!.toJson(),
      if (claim != null) 'claim': claim!.toJson(),
      if (needsKey != null) 'details': needsKey!.toJson(),
      if (makerCode != null) 'details': makerCode!.toJson(),
      if (consent != null) 'details': consent!.toJson(),
    },
  };

  @override
  List<Object?> get props => [
    code,
    message,
    device,
    claim,
    needsKey,
    makerCode,
    consent,
  ];
}

/// `409 claimed` on `POST /v1/cameras`: the camera belongs to another
/// home. [ask] (a short-lived cloud ticket) lets this person ask its owner
/// to join.
class ClaimDetail extends Equatable {
  const ClaimDetail({required this.ask});

  factory ClaimDetail.fromJson(Json j) => ClaimDetail(ask: j['ask'] as String);

  final String ask;

  Json toJson() => {'ask': ask};

  @override
  String toString() => 'ClaimDetail(<redacted>)';

  @override
  List<Object?> get props => [ask];
}

/// `409 needs_key` from a cloud clip (contracts/recording.md → Playing): it
/// was sealed with a key the hub inside the app wasn't given
/// (`error.details.keyId`).
class NeedsKey extends Equatable {
  const NeedsKey({required this.keyId});

  factory NeedsKey.fromJson(Json j) => NeedsKey(keyId: j['keyId'] as String);

  /// The error's code.
  static const code = 'needs_key';

  final String keyId;

  Json toJson() => {'keyId': keyId};

  @override
  List<Object?> get props => [keyId];
}

/// `409 maker_code_needed` on `POST /v1/cameras` (ADR 0060): the maker's
/// login sent a code to [sentTo] (masked by the maker); the same request
/// with `makerCode` finishes it.
class MakerCodeNeeded extends Equatable {
  const MakerCodeNeeded({required this.sentTo});

  factory MakerCodeNeeded.fromJson(Json j) =>
      MakerCodeNeeded(sentTo: j['sentTo'] as String);

  /// The error's code.
  static const code = 'maker_code_needed';

  final String sentTo;

  Json toJson() => {'sentTo': sentTo};

  @override
  List<Object?> get props => [sentTo];
}

/// `409 maker_consent_needed` (ADR 0064): the owner allows the hub on the
/// maker's own consent page at [url] (Google's, for Nest), in the phone's
/// browser, then sends back the address it ended on (`oauth.code`).
class MakerConsentNeeded extends Equatable {
  const MakerConsentNeeded({required this.url});

  factory MakerConsentNeeded.fromJson(Json j) =>
      MakerConsentNeeded(url: j['url'] as String);

  /// The error's code.
  static const code = 'maker_consent_needed';

  final String url;

  Json toJson() => {'url': url};

  @override
  List<Object?> get props => [url];
}

/// Server → client messages on `GET /v1/ws`.
sealed class WsMessage extends Equatable {
  const WsMessage();

  factory WsMessage.fromJson(Json j) => switch (j['type']) {
    'camera' => WsCamera(Camera.fromJson(asJson(j['camera']))),
    'event' => WsEvent(
      HubEvent.fromJson(asJson(j['event'])),
      notify: j['notify'] as bool? ?? false,
    ),
    'mode' => WsMode(ModeState.fromJson(asJson(j['mode']))),
    'clip' => WsClip(HubClip.fromJson(asJson(j['clip']))),
    'clipDeleted' => WsClipDeleted(
      j['clipId'] as String,
      cameraId: j['cameraId'] as String?,
    ),
    'groups' => WsGroups(GroupList.fromJson(j).groups),
    'access' => WsAccess(Device.fromJson(asJson(j['device']))),
    'ring' => WsRing(
      HubEvent.fromJson(asJson(j['event'])),
      cameraName: j['cameraName'] as String,
      quiet: j['quiet'] as bool? ?? false,
      notify: j['notify'] as bool? ?? false,
    ),
    'recordingStopped' => WsRecordingStopped(
      cameraId: j['cameraId'] as String,
      clipId: j['clipId'] as String,
      reason: j['reason'] as String,
    ),
    'pairRequest' => WsPairRequest(
      PairRequestInfo.fromJson(asJson(j['request'])),
    ),
    'pairRequestClosed' => WsPairRequestClosed(
      j['requestId'] as String,
      PairRequestState.fromWire(j['state']),
    ),
    'ping' => const WsPing(),
    final Object? other => WsUnknown('$other'),
  };

  Json toJson();
}

final class WsCamera extends WsMessage {
  const WsCamera(this.camera);
  final Camera camera;

  @override
  Json toJson() => {'type': 'camera', 'camera': camera.toJson()};

  @override
  List<Object?> get props => [camera];
}

/// An event started or changed. [notify] (ADR 0109): this device may show
/// it as an alert, only on the update that announces a new event and where
/// a push would go (the hub decides: Away, its scope, mutes, quiet hours).
/// An older hub sends none: false.
final class WsEvent extends WsMessage {
  const WsEvent(this.event, {this.notify = false});
  final HubEvent event;
  final bool notify;

  @override
  Json toJson() => {'type': 'event', 'event': event.toJson(), 'notify': notify};

  @override
  List<Object?> get props => [event, notify];
}

final class WsMode extends WsMessage {
  const WsMode(this.mode);
  final ModeState mode;

  @override
  Json toJson() => {'type': 'mode', 'mode': mode.toJson()};

  @override
  List<Object?> get props => [mode];
}

final class WsPing extends WsMessage {
  const WsPing();

  @override
  Json toJson() => {'type': 'ping'};

  @override
  List<Object?> get props => const [];
}

/// A message type this app version doesn't know (ignored).
final class WsUnknown extends WsMessage {
  const WsUnknown(this.type);
  final String type;

  @override
  Json toJson() => {'type': type};

  @override
  List<Object?> get props => [type];
}

final class WsClip extends WsMessage {
  const WsClip(this.clip);
  final HubClip clip;

  @override
  Json toJson() => {'type': 'clip', 'clip': clip.toJson()};

  @override
  List<Object?> get props => [clip];
}

final class WsClipDeleted extends WsMessage {
  const WsClipDeleted(this.clipId, {this.cameraId});
  final String clipId;
  final String? cameraId;

  @override
  Json toJson() => {
    'type': 'clipDeleted',
    'clipId': clipId,
    if (cameraId != null) 'cameraId': cameraId,
  };

  @override
  List<Object?> get props => [clipId, cameraId];
}

/// The groups changed (this device's view): refetch cameras.
final class WsGroups extends WsMessage {
  const WsGroups(this.groups);
  final List<Group> groups;

  @override
  Json toJson() => {
    'type': 'groups',
    'groups': groups.map((g) => g.toJson()).toList(),
  };

  @override
  List<Object?> get props => [groups];
}

/// This device's role, scope or access changed: refetch cameras.
final class WsAccess extends WsMessage {
  const WsAccess(this.device);
  final Device device;

  @override
  Json toJson() => {'type': 'access', 'device': device.toJson()};

  @override
  List<Object?> get props => [device];
}

/// A doorbell rang (ADR 0023), as this device hears it: [quiet] in its
/// quiet hours. The hub sends none for a camera or kind it muted. [notify]
/// (ADR 0109): this device may show it as an alert (quietly when [quiet]);
/// an older hub sends none: false.
final class WsRing extends WsMessage {
  const WsRing(
    this.event, {
    required this.cameraName,
    this.quiet = false,
    this.notify = false,
  });
  final HubEvent event;
  final String cameraName;
  final bool quiet;
  final bool notify;

  @override
  Json toJson() => {
    'type': 'ring',
    'event': event.toJson(),
    'cameraName': cameraName,
    'quiet': quiet,
    'notify': notify,
  };

  @override
  List<Object?> get props => [event, cameraName, quiet, notify];
}

/// A manual recording ended on its own (2026-10-17): [reason] is
/// `time_limit`, `size_limit`, `disk_full` or `privacy`. Its final `clip`
/// message follows.
final class WsRecordingStopped extends WsMessage {
  const WsRecordingStopped({
    required this.cameraId,
    required this.clipId,
    required this.reason,
  });
  final String cameraId;
  final String clipId;
  final String reason;

  @override
  Json toJson() => {
    'type': 'recordingStopped',
    'cameraId': cameraId,
    'clipId': clipId,
    'reason': reason,
  };

  @override
  List<Object?> get props => [cameraId, clipId, reason];
}

/// Someone scanned the hub's code and asks to join (ADR 0107; owners and
/// admins only).
final class WsPairRequest extends WsMessage {
  const WsPairRequest(this.request);
  final PairRequestInfo request;

  @override
  Json toJson() => {'type': 'pairRequest', 'request': request.toJson()};

  @override
  List<Object?> get props => [request];
}

/// A request was approved, denied, cancelled or expired.
final class WsPairRequestClosed extends WsMessage {
  const WsPairRequestClosed(this.requestId, this.state);
  final String requestId;
  final PairRequestState state;

  @override
  Json toJson() => {
    'type': 'pairRequestClosed',
    'requestId': requestId,
    'state': state.name,
  };

  @override
  List<Object?> get props => [requestId, state];
}

/// A history video: events that happen together share one (contracts →
/// Clips). Deleted after the retention period unless [kept].
class HubClip extends Equatable {
  const HubClip({
    required this.id,
    required this.cameraId,
    required this.startedAt,
    required this.durationMs,
    required this.sizeBytes,
    this.kinds = const [],
    this.kept = false,
    this.title,
    this.recording = false,
    this.capturing = false,
    this.manual = false,
    this.hasThumbnail = false,
    this.expiresAt,
    this.continuous = false,
    this.timelapse = false,
  });

  factory HubClip.fromJson(Json j) {
    final recording = j['recording'] as bool? ?? false;
    return HubClip(
      id: j['id'] as String,
      cameraId: j['cameraId'] as String,
      startedAt: parseTime(j['startedAt']),
      durationMs: asInt(j['durationMs']),
      sizeBytes: asInt(j['sizeBytes']),
      kinds: asStrings(j['kinds']),
      kept: j['kept'] as bool? ?? false,
      title: j['title'] as String?,
      recording: recording,
      // An older hub doesn't say: it recorded from the press, as it claimed.
      capturing: j['capturing'] as bool? ?? recording,
      manual: j['manual'] as bool? ?? false,
      hasThumbnail: j['hasThumbnail'] as bool? ?? false,
      expiresAt: parseTimeOrNull(j['expiresAt']),
      continuous: j['continuous'] as bool? ?? false,
      // Time lapse (ADR 0039).
      timelapse: j['timelapse'] as bool? ?? false,
    );
  }

  final String id;
  final String cameraId;
  final DateTime startedAt;

  /// So far, while [recording].
  final int durationMs;
  final int sizeBytes;

  /// What was detected during the clip.
  final List<String> kinds;

  /// Saved: never deleted automatically.
  final bool kept;
  final String? title;

  /// Still growing (its event is ongoing, or a manual recording runs).
  final bool recording;

  /// Video is being written right now (only while [recording]). A manual
  /// recording starts without it, until the stream's next keyframe; it
  /// turns false again while the camera sends nothing.
  final bool capturing;

  /// Recorded with Record, not for an event.
  final bool manual;
  final bool hasThumbnail;

  /// When the hub deletes it; null when [kept].
  final DateTime? expiresAt;

  /// A minute of continuous video (recording to the hub, ADR 0036), not an
  /// event clip. Older hubs leave it out.
  final bool continuous;

  /// A time lapse (ADR 0039): kept, played at its own rate. Older hubs
  /// leave it out.
  final bool timelapse;

  Json toJson() => {
    'id': id,
    'cameraId': cameraId,
    'startedAt': formatTime(startedAt),
    'durationMs': durationMs,
    'sizeBytes': sizeBytes,
    'kinds': kinds,
    'kept': kept,
    'title': title,
    'recording': recording,
    'capturing': capturing,
    'manual': manual,
    'hasThumbnail': hasThumbnail,
    'expiresAt': formatTimeOrNull(expiresAt),
    if (continuous) 'continuous': true,
    if (timelapse) 'timelapse': true,
  };

  /// Finishing a clip ([recording] false) ends its capture too.
  HubClip copyWith({
    String? id,
    DateTime? startedAt,
    int? durationMs,
    int? sizeBytes,
    List<String>? kinds,
    bool? kept,
    String? title,
    bool clearTitle = false,
    bool? recording,
    bool? capturing,
    DateTime? expiresAt,
    bool clearExpires = false,
  }) {
    final stillRecording = recording ?? this.recording;
    return HubClip(
      id: id ?? this.id,
      cameraId: cameraId,
      startedAt: startedAt ?? this.startedAt,
      durationMs: durationMs ?? this.durationMs,
      sizeBytes: sizeBytes ?? this.sizeBytes,
      kinds: kinds ?? this.kinds,
      kept: kept ?? this.kept,
      title: clearTitle ? null : (title ?? this.title),
      recording: stillRecording,
      capturing: stillRecording && (capturing ?? this.capturing),
      manual: manual,
      hasThumbnail: hasThumbnail,
      expiresAt: clearExpires ? null : (expiresAt ?? this.expiresAt),
      continuous: continuous,
      timelapse: timelapse,
    );
  }

  @override
  List<Object?> get props => [
    id,
    cameraId,
    startedAt,
    durationMs,
    sizeBytes,
    kinds,
    kept,
    title,
    recording,
    capturing,
    manual,
    hasThumbnail,
    expiresAt,
    continuous,
    timelapse,
  ];
}

/// `GET /v1/clips` page, newest first.
class ClipPage extends Equatable {
  const ClipPage({required this.clips, this.nextBefore});

  factory ClipPage.fromJson(Json j) => ClipPage(
    clips: asJsonList(j['clips']).map(HubClip.fromJson).toList(),
    nextBefore: j['nextBefore'] as String?,
  );

  final List<HubClip> clips;
  final String? nextBefore;

  Json toJson() => {
    'clips': clips.map((c) => c.toJson()).toList(),
    'nextBefore': nextBefore,
  };

  @override
  List<Object?> get props => [clips, nextBefore];
}

/// `PATCH /v1/clips/{id}`: either field may be omitted; `title: ""` clears.
class ClipPatch extends Equatable {
  const ClipPatch({this.title, this.kept});

  factory ClipPatch.fromJson(Json j) =>
      ClipPatch(title: j['title'] as String?, kept: j['kept'] as bool?);

  final String? title;
  final bool? kept;

  Json toJson() => {'title': ?title, 'kept': ?kept};

  @override
  List<Object?> get props => [title, kept];
}

/// `POST /v1/clips/{id}/trim` (cuts at keyframes, never re-encodes).
class TrimRequest extends Equatable {
  const TrimRequest({
    required this.startMs,
    required this.endMs,
    this.saveAsNew = true,
  });

  factory TrimRequest.fromJson(Json j) => TrimRequest(
    startMs: asInt(j['startMs']),
    endMs: asInt(j['endMs']),
    saveAsNew: j['saveAsNew'] as bool? ?? true,
  );

  final int startMs;
  final int endMs;

  /// A new kept clip (true) or the original replaced in place (false).
  final bool saveAsNew;

  Json toJson() => {'startMs': startMs, 'endMs': endMs, 'saveAsNew': saveAsNew};

  @override
  List<Object?> get props => [startMs, endMs, saveAsNew];
}

/// `GET /v1/storage`.
class Storage extends Equatable {
  const Storage({
    required this.clipCount,
    required this.clipBytes,
    required this.keptCount,
    required this.keptBytes,
    required this.retentionDays,
    required this.diskFreeBytes,
    required this.diskTotalBytes,
    this.recordingPaused = false,
    this.continuousCount = 0,
    this.continuousBytes = 0,
  });

  factory Storage.fromJson(Json j) => Storage(
    clipCount: asInt(j['clipCount']),
    clipBytes: asInt(j['clipBytes']),
    keptCount: asInt(j['keptCount']),
    keptBytes: asInt(j['keptBytes']),
    retentionDays: asInt(j['retentionDays']),
    diskFreeBytes: asInt(j['diskFreeBytes']),
    diskTotalBytes: asInt(j['diskTotalBytes']),
    recordingPaused: j['recordingPaused'] == true,
    continuousCount: asInt(j['continuousCount']),
    continuousBytes: asInt(j['continuousBytes']),
  );

  final int clipCount;
  final int clipBytes;
  final int keptCount;
  final int keptBytes;
  final int retentionDays;
  final int diskFreeBytes;
  final int diskTotalBytes;

  /// The disk is full: new clips wait (`WhenFull`).
  final bool recordingPaused;

  /// Continuous video (recording to the hub, ADR 0036), apart from clips.
  final int continuousCount;
  final int continuousBytes;

  Json toJson() => {
    'clipCount': clipCount,
    'clipBytes': clipBytes,
    'keptCount': keptCount,
    'keptBytes': keptBytes,
    'retentionDays': retentionDays,
    'diskFreeBytes': diskFreeBytes,
    'diskTotalBytes': diskTotalBytes,
    'recordingPaused': recordingPaused,
    if (continuousCount > 0) 'continuousCount': continuousCount,
    if (continuousBytes > 0) 'continuousBytes': continuousBytes,
  };

  @override
  List<Object?> get props => [
    clipCount,
    clipBytes,
    keptCount,
    keptBytes,
    retentionDays,
    diskFreeBytes,
    diskTotalBytes,
    recordingPaused,
    continuousCount,
    continuousBytes,
  ];
}

/// Where finished clips are copied (`ClipTarget` in the contract).
sealed class ClipTarget extends Equatable {
  const ClipTarget();

  factory ClipTarget.fromJson(Json j) => switch (j['kind']) {
    'folder' => FolderTarget(path: j['path'] as String? ?? ''),
    's3' => BucketTarget(
      endpoint: j['endpoint'] as String? ?? '',
      region: j['region'] as String? ?? '',
      bucket: j['bucket'] as String? ?? '',
      prefix: j['prefix'] as String? ?? '',
      accessKeyId: j['accessKeyId'] as String? ?? '',
      secretAccessKey: j['secretAccessKey'] as String?,
      hasSecret: j['hasSecret'] as bool? ?? false,
    ),
    _ => const HubTarget(),
  };

  Json toJson();
}

/// Only the hub's own disk.
final class HubTarget extends ClipTarget {
  const HubTarget();

  @override
  Json toJson() => {'kind': 'hub'};

  @override
  List<Object?> get props => const [];
}

/// A folder on the hub machine (a mounted NAS share).
final class FolderTarget extends ClipTarget {
  const FolderTarget({required this.path});
  final String path;

  @override
  Json toJson() => {'kind': 'folder', 'path': path};

  @override
  List<Object?> get props => [path];
}

/// An S3-compatible bucket.
final class BucketTarget extends ClipTarget {
  const BucketTarget({
    required this.endpoint,
    required this.region,
    required this.bucket,
    required this.prefix,
    required this.accessKeyId,
    this.secretAccessKey,
    this.hasSecret = false,
  });

  final String endpoint;
  final String region;
  final String bucket;
  final String prefix;
  final String accessKeyId;

  /// Write-only: only when changing it; the hub never sends it back.
  final String? secretAccessKey;

  /// The hub holds a secret for [accessKeyId].
  final bool hasSecret;

  @override
  Json toJson() => {
    'kind': 's3',
    'endpoint': endpoint,
    'region': region,
    'bucket': bucket,
    'prefix': prefix,
    'accessKeyId': accessKeyId,
    'secretAccessKey': ?secretAccessKey,
    'hasSecret': hasSecret,
  };

  @override
  List<Object?> get props => [
    endpoint,
    region,
    bucket,
    prefix,
    accessKeyId,
    secretAccessKey,
    hasSecret,
  ];
}

/// How copying to the target is going.
class TargetStatus extends Equatable {
  const TargetStatus({
    required this.pending,
    required this.copied,
    this.lastCopyAt,
    this.lastError,
  });

  factory TargetStatus.fromJson(Json j) => TargetStatus(
    pending: asInt(j['pending']),
    copied: asInt(j['copied']),
    lastCopyAt: parseTimeOrNull(j['lastCopyAt']),
    lastError: j['lastError'] as String?,
  );

  final int pending;
  final int copied;
  final DateTime? lastCopyAt;
  final String? lastError;

  Json toJson() => {
    'pending': pending,
    'copied': copied,
    'lastCopyAt': formatTimeOrNull(lastCopyAt),
    'lastError': lastError,
  };

  @override
  List<Object?> get props => [pending, copied, lastCopyAt, lastError];
}

/// `GET/PUT /v1/storage/target` (owner).
/// What the hub does when its disk is nearly full (`WhenFull`). Either way,
/// copied clips give up the hub's file first and saved clips stay.
enum WhenFull {
  deleteOldest('delete_oldest'),
  stopRecording('stop_recording');

  WhenFull(this.wire);
  final String wire;

  static WhenFull parse(Object? s) =>
      values.firstWhere((v) => v.wire == s, orElse: () => deleteOldest);
}

class StorageTarget extends Equatable {
  const StorageTarget({
    this.target = const HubTarget(),
    this.retentionDays = 30,
    this.hubDays = 2,
    this.whenFull = WhenFull.deleteOldest,
    this.keepFreePercent = 10,
    this.status,
  });

  factory StorageTarget.fromJson(Json j) => StorageTarget(
    target: ClipTarget.fromJson(asJson(j['target'])),
    retentionDays: asInt(j['retentionDays'], 30),
    hubDays: asInt(j['hubDays'], 2),
    whenFull: WhenFull.parse(j['whenFull']),
    keepFreePercent: asInt(j['keepFreePercent'], 10),
    status: j['status'] == null
        ? null
        : TargetStatus.fromJson(asJson(j['status'])),
  );

  final ClipTarget target;

  /// Unkept clips are deleted everywhere after this many days.
  final int retentionDays;

  /// The hub keeps its own video this long once copied.
  final int hubDays;

  /// When less than [keepFreePercent] of the hub's disk is free.
  final WhenFull whenFull;

  /// 1–50 %.
  final int keepFreePercent;

  /// Read-only; only for a folder or a bucket.
  final TargetStatus? status;

  StorageTarget copyWith({
    ClipTarget? target,
    int? retentionDays,
    int? hubDays,
    WhenFull? whenFull,
    int? keepFreePercent,
  }) => StorageTarget(
    target: target ?? this.target,
    retentionDays: retentionDays ?? this.retentionDays,
    hubDays: hubDays ?? this.hubDays,
    whenFull: whenFull ?? this.whenFull,
    keepFreePercent: keepFreePercent ?? this.keepFreePercent,
    status: status,
  );

  Json toJson() => {
    'target': target.toJson(),
    'retentionDays': retentionDays,
    'hubDays': hubDays,
    'whenFull': whenFull.wire,
    'keepFreePercent': keepFreePercent,
    if (status != null) 'status': status!.toJson(),
  };

  @override
  List<Object?> get props => [
    target,
    retentionDays,
    hubDays,
    whenFull,
    keepFreePercent,
    status,
  ];
}

/// What happened, in the activity log (`AuditAction` in the contract).
enum AuditAction {
  paired,
  deviceRemoved,
  inviteCreated,
  hubRenamed,
  mode,
  automationSaved,
  cameraAdded,
  cameraRenamed,
  cameraRemoved,
  cameraSettings,
  privacy,
  light,
  siren,
  watched,
  talked,
  recordingStarted,
  recordingStopped,
  eventDeleted,
  clipDeleted,
  storageSaved,
  cloudChanged,
  roleChanged,
  accessChanged,
  groupCreated,
  groupChanged,
  groupDeleted,
  accountLinked,
  accountUnlinked,
  rejoined,
  restored,
  joinApproved,

  /// The hub's own email settings saved (`detail`: `on` | `off`).
  emailSaved,

  /// Automations (ADR 0038): a rule made, changed, switched or deleted,
  /// and a rule's run (`detail`: `ok` | `failed` | `test`).
  automationChanged,
  automationRan,

  // ---- media and storage (2026-10-17)
  /// The camera's card was formatted (the camera is the subject).
  cardFormatted,

  /// Camera time from the hub (ADR 0043): `detail` the hub's new zone, or
  /// `on` | `off`.
  hubTimeChanged,

  // ---- access requests (ADR 0107)
  /// Someone asked to join with the hub's code (the actor and subject are
  /// the asking phone; `detail` `away` through the rendezvous).
  pairRequested,

  /// An owner or admin let them in (`subject` the new device, `detail` the
  /// role).
  pairApproved,

  /// An owner or admin said no (`subject` the asking phone).
  pairDenied,

  /// The hub's local AI switched (`detail` `detection on`, no subject) or
  /// a camera's use of it (`on` | `off`, the camera as `subject`).
  aiSwitched,

  /// A camera's sound alerts switched (`loud on`, `cry off`).
  soundSwitched,

  /// From a newer hub: shown generically.
  unknown;

  static AuditAction fromWire(Object? v) =>
      values.firstWhere((a) => a.name == v, orElse: () => unknown);
}

/// One line of the activity log (owner only).
class AuditEntry extends Equatable {
  const AuditEntry({
    required this.id,
    required this.at,
    required this.actor,
    required this.action,
    this.wireAction,
    this.deviceId,
    this.subject,
    this.subjectId,
    this.detail,
  });

  factory AuditEntry.fromJson(Json j) => AuditEntry(
    id: j['id'] as String,
    at: parseTime(j['at']),
    actor: j['actor'] as String? ?? '',
    deviceId: j['deviceId'] as String?,
    action: AuditAction.fromWire(j['action']),
    wireAction: j['action'] as String?,
    subject: j['subject'] as String?,
    subjectId: j['subjectId'] as String?,
    detail: j['detail'] as String?,
  );

  final String id;
  final DateTime at;

  /// A device's name, or why the hub did it ("Everyone left").
  final String actor;

  /// Null when the hub did it by itself.
  final String? deviceId;
  final AuditAction action;

  /// The action as sent (kept for actions this app doesn't know).
  final String? wireAction;
  final String? subject;
  final String? subjectId;
  final String? detail;

  Json toJson() => {
    'id': id,
    'at': formatTime(at),
    'actor': actor,
    'deviceId': deviceId,
    'action': wireAction ?? action.name,
    'subject': subject,
    'subjectId': subjectId,
    'detail': detail,
  };

  @override
  List<Object?> get props => [
    id,
    at,
    actor,
    deviceId,
    action,
    wireAction,
    subject,
    subjectId,
    detail,
  ];
}

class AuditPage extends Equatable {
  const AuditPage({required this.entries, this.nextBefore});

  factory AuditPage.fromJson(Json j) => AuditPage(
    entries: asJsonList(j['entries']).map(AuditEntry.fromJson).toList(),
    nextBefore: j['nextBefore'] as String?,
  );

  final List<AuditEntry> entries;
  final String? nextBefore;

  Json toJson() => {
    'entries': entries.map((e) => e.toJson()).toList(),
    'nextBefore': nextBefore,
  };

  @override
  List<Object?> get props => [entries, nextBefore];
}

/// A recording on a camera's SD card.
class Recording extends Equatable {
  const Recording({
    required this.id,
    required this.start,
    required this.end,
    required this.sizeBytes,
    this.stream = 'sub',
  });

  factory Recording.fromJson(Json j) => Recording(
    id: j['id'] as String,
    start: parseTime(j['start']),
    end: parseTime(j['end']),
    sizeBytes: asInt(j['sizeBytes']),
    stream: j['stream'] as String? ?? 'sub',
  );

  /// Opaque; plays at `GET /v1/cameras/{cameraId}/recordings/{id}`.
  final String id;
  final DateTime start;
  final DateTime end;
  final int sizeBytes;
  final String stream;

  Duration get duration => end.difference(start);

  Json toJson() => {
    'id': id,
    'start': formatTime(start),
    'end': formatTime(end),
    'sizeBytes': sizeBytes,
    'stream': stream,
  };

  @override
  List<Object?> get props => [id, start, end, sizeBytes, stream];
}

class RecordingList extends Equatable {
  const RecordingList(this.recordings);

  factory RecordingList.fromJson(Json j) => RecordingList(
    asJsonList(j['recordings']).map(Recording.fromJson).toList(),
  );

  final List<Recording> recordings;

  Json toJson() => {'recordings': recordings.map((r) => r.toJson()).toList()};

  @override
  List<Object?> get props => [recordings];
}

/// Days of a month (camera-local) with recordings.
class RecordingDays extends Equatable {
  const RecordingDays(this.days);

  factory RecordingDays.fromJson(Json j) => RecordingDays(
    ((j['days'] as List?) ?? const []).map((d) => (d as num).toInt()).toList(),
  );

  final List<int> days;

  Json toJson() => {'days': days};

  @override
  List<Object?> get props => [days];
}
