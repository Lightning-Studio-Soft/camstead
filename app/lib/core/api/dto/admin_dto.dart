import 'package:camstead/core/api/dto/hub_dto.dart'
    show MakerApiKey, OAuthSignIn;
import 'package:camstead/core/api/dto/hub_time_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:equatable/equatable.dart';

// Camera time from the hub (2026-10-17, ADR 0043).
export 'package:camstead/core/api/dto/hub_time_dto.dart';
export 'package:camstead/core/api/dto/ptz_settings_dto.dart' show Bounds;

/// Camera administration and advanced network (contracts/hub-api.md →
/// "Camera administration", "Advanced network"; ADR 0041). Passwords are
/// write-only: nothing here reads one back, and their `toString` hides them.

// ------------------------------------------------------------------ users

/// `admin` (everything) or `guest` (watch only).
enum UserLevel {
  admin,
  guest;

  static UserLevel parse(Object? v) =>
      v == 'admin' ? UserLevel.admin : UserLevel.guest;
}

class CameraUser extends Equatable {
  const CameraUser({required this.name, required this.level, this.hub = false});

  factory CameraUser.fromJson(Json j) => CameraUser(
    name: j['name'] as String? ?? '',
    level: UserLevel.parse(j['level']),
    hub: j['hub'] as bool? ?? false,
  );

  final String name;
  final UserLevel level;

  /// The hub logs in with it: never deleted; its password changes only
  /// through Secure.
  final bool hub;

  Json toJson() => {'name': name, 'level': level.name, if (hub) 'hub': true};

  @override
  List<Object?> get props => [name, level, hub];
}

/// `GET /v1/cameras/{id}/users`.
class CameraUsers extends Equatable {
  const CameraUsers({
    required this.users,
    required this.levels,
    required this.nameLength,
    required this.passwordLength,
    this.factoryPassword = false,
  });

  factory CameraUsers.fromJson(Json j) => CameraUsers(
    users: asJsonList(j['users']).map(CameraUser.fromJson).toList(),
    levels: asStrings(j['levels']).map(UserLevel.parse).toList(),
    nameLength: Bounds.fromJson(asJson(j['nameLength'])),
    passwordLength: Bounds.fromJson(asJson(j['passwordLength'])),
    factoryPassword: j['factoryPassword'] as bool? ?? false,
  );

  final List<CameraUser> users;
  final List<UserLevel> levels;
  final Bounds nameLength;
  final Bounds passwordLength;

  /// The hub logs in with the camera's factory password (none).
  final bool factoryPassword;

  CameraUser? user(String name) =>
      users.where((u) => u.name == name).firstOrNull;

  CameraUser? get hubUser => users.where((u) => u.hub).firstOrNull;

  int get admins => users.where((u) => u.level == UserLevel.admin).length;

  /// The hub keeps it: its login, or the only admin.
  bool keeps(CameraUser u) =>
      u.hub || (u.level == UserLevel.admin && admins <= 1);

  /// A name the hub can make that no user has.
  String? nameProblem(String name) {
    final n = name.trim();
    if (n.length < nameLength.min || n.length > nameLength.max) return 'length';
    if (!RegExp(r'^[A-Za-z0-9._-]+$').hasMatch(n)) return 'characters';
    if (users.any((u) => u.name.toLowerCase() == n.toLowerCase())) {
      return 'taken';
    }
    return null;
  }

  /// A password every camera interface takes: printable, no spaces.
  String? passwordProblem(String password) {
    if (password.length < passwordLength.min ||
        password.length > passwordLength.max) {
      return 'length';
    }
    if (!RegExp(r'^[\x21-\x7e]+$').hasMatch(password)) return 'characters';
    return null;
  }

  Json toJson() => {
    'users': users.map((u) => u.toJson()).toList(),
    'levels': levels.map((l) => l.name).toList(),
    'nameLength': nameLength.toJson(),
    'passwordLength': passwordLength.toJson(),
    if (factoryPassword) 'factoryPassword': true,
  };

  @override
  List<Object?> get props => [
    users,
    levels,
    nameLength,
    passwordLength,
    factoryPassword,
  ];
}

/// `POST /v1/cameras/{id}/users`.
class NewCameraUser extends Equatable {
  const NewCameraUser({
    required this.name,
    required this.password,
    required this.level,
  });

  factory NewCameraUser.fromJson(Json j) => NewCameraUser(
    name: j['name'] as String? ?? '',
    password: j['password'] as String? ?? '',
    level: UserLevel.parse(j['level']),
  );

  final String name;
  final String password;
  final UserLevel level;

  Json toJson() => {'name': name, 'password': password, 'level': level.name};

  @override
  String toString() => 'NewCameraUser($name, ${level.name})';

  @override
  List<Object?> get props => [name, password, level];
}

/// `PUT /v1/cameras/{id}/users/{name}/password`.
class PasswordRequest extends Equatable {
  const PasswordRequest(this.password);

  factory PasswordRequest.fromJson(Json j) =>
      PasswordRequest(j['password'] as String? ?? '');

  final String password;

  Json toJson() => {'password': password};

  @override
  String toString() => 'PasswordRequest(…)';

  @override
  List<Object?> get props => [password];
}

/// `PUT /v1/cameras/{id}/password` (ADR 0044): the camera's password given
/// again; [cloudPassword] too for a Tapo camera (ADR 0059), where an empty
/// [password] keeps its Camera Account as it is; [makerCode] when a Ring
/// camera signs in to its account again (ADR 0061).
class CameraPasswordRequest extends Equatable {
  const CameraPasswordRequest(
    this.password, {
    this.cloudPassword,
    this.makerCode,
    this.oauth,
    this.makerKey,
  });

  factory CameraPasswordRequest.fromJson(Json j) => CameraPasswordRequest(
    j['password'] as String? ?? '',
    cloudPassword: j['cloudPassword'] as String?,
    makerCode: j['makerCode'] as String?,
    oauth: j['oauth'] == null ? null : OAuthSignIn.fromJson(asJson(j['oauth'])),
    makerKey: j['makerKey'] == null
        ? null
        : MakerApiKey.fromJson(asJson(j['makerKey'])),
  );

  final String password;
  final String? cloudPassword;

  /// The code the maker's account sent (`409 maker_code_needed`).
  final String? makerCode;

  /// Google Nest's consent again (ADR 0064): with an empty [password], the
  /// hub keeps the camera's client and answers `409 maker_consent_needed`;
  /// then its `code` is what the browser ended on.
  final OAuthSignIn? oauth;

  /// Wyze's sign-in again (ADR 0070): the developer API key and its id.
  final MakerApiKey? makerKey;

  Json toJson() => {
    'password': password,
    'cloudPassword': ?cloudPassword,
    'makerCode': ?makerCode,
    if (oauth != null) 'oauth': oauth!.toJson(),
    if (makerKey != null) 'makerKey': makerKey!.toJson(),
  };

  @override
  String toString() => 'CameraPasswordRequest(…)';

  @override
  List<Object?> get props => [
    password,
    cloudPassword,
    makerCode,
    oauth,
    makerKey,
  ];
}

// ------------------------------------------------------------------- time

enum CameraHourFormat {
  h24('24h'),
  h12('12h');

  CameraHourFormat(this.wire);
  final String wire;

  static CameraHourFormat? parse(Object? v) =>
      CameraHourFormat.values.where((f) => f.wire == v).firstOrNull;
}

enum CameraDateFormat {
  dmy('DMY'),
  mdy('MDY'),
  ymd('YMD');

  CameraDateFormat(this.wire);
  final String wire;

  static CameraDateFormat? parse(Object? v) =>
      CameraDateFormat.values.where((f) => f.wire == v).firstOrNull;
}

/// The [week]th [weekday] (0 Sunday) of [month], week 5 the last, at
/// [hour]:[minute].
class DstMoment extends Equatable {
  const DstMoment({
    required this.month,
    required this.week,
    required this.weekday,
    required this.hour,
    required this.minute,
  });

  factory DstMoment.fromJson(Json j) => DstMoment(
    month: asInt(j['month'], 1),
    week: asInt(j['week'], 1),
    weekday: asInt(j['weekday']),
    hour: asInt(j['hour']),
    minute: asInt(j['minute']),
  );

  final int month;
  final int week;
  final int weekday;
  final int hour;
  final int minute;

  Json toJson() => {
    'month': month,
    'week': week,
    'weekday': weekday,
    'hour': hour,
    'minute': minute,
  };

  @override
  List<Object?> get props => [month, week, weekday, hour, minute];
}

class Dst extends Equatable {
  const Dst({
    required this.enabled,
    required this.offsetMinutes,
    required this.start,
    required this.end,
  });

  factory Dst.fromJson(Json j) => Dst(
    enabled: j['enabled'] as bool? ?? false,
    offsetMinutes: asInt(j['offsetMinutes'], 60),
    start: DstMoment.fromJson(asJson(j['start'])),
    end: DstMoment.fromJson(asJson(j['end'])),
  );

  final bool enabled;
  final int offsetMinutes;
  final DstMoment start;
  final DstMoment end;

  Dst copyWith({bool? enabled}) => Dst(
    enabled: enabled ?? this.enabled,
    offsetMinutes: offsetMinutes,
    start: start,
    end: end,
  );

  Json toJson() => {
    'enabled': enabled,
    'offsetMinutes': offsetMinutes,
    'start': start.toJson(),
    'end': end.toJson(),
  };

  @override
  List<Object?> get props => [enabled, offsetMinutes, start, end];
}

/// `GET /v1/cameras/{id}/time`.
class CameraTime extends Equatable {
  const CameraTime({
    required this.revision,
    required this.utcOffsetMinutes,
    required this.offsets,
    required this.localTime,
    this.dst,
    this.dstOffsets = const [],
    this.hourFormat,
    this.dateFormat,
    this.dateFormats = const [],
    this.dstNow,
    this.driftSeconds,
    this.ntp,
    this.follows,
  });

  factory CameraTime.fromJson(Json j) => CameraTime(
    revision: j['revision'] as String? ?? '',
    utcOffsetMinutes: asInt(j['utcOffsetMinutes']),
    offsets: Bounds.fromJson(asJson(j['offsets'])),
    dst: j['dst'] == null ? null : Dst.fromJson(asJson(j['dst'])),
    dstOffsets: ((j['dstOffsets'] as List?) ?? const [])
        .map((v) => (v as num).toInt())
        .toList(),
    hourFormat: CameraHourFormat.parse(j['hourFormat']),
    dateFormat: CameraDateFormat.parse(j['dateFormat']),
    dateFormats: asStrings(j['dateFormats'])
        .map(CameraDateFormat.parse)
        .whereType<CameraDateFormat>()
        .toList(),
    localTime: j['localTime'] as String? ?? '',
    dstNow: j['dstNow'] as bool?,
    driftSeconds: (j['driftSeconds'] as num?)?.toInt(),
    ntp: j['ntp'] as bool?,
    follows: j['follows'] == null
        ? null
        : ZoneFollow.fromJson(asJson(j['follows'])),
  );

  final String revision;

  /// Standard time, minutes east of UTC (New York: -300).
  final int utcOffsetMinutes;
  final Bounds offsets;
  final Dst? dst;
  final List<int> dstOffsets;
  final CameraHourFormat? hourFormat;
  final CameraDateFormat? dateFormat;
  final List<CameraDateFormat> dateFormats;

  /// The camera's clock as read, its local time (`2026-10-17T13:34:10`).
  final String localTime;
  final bool? dstNow;

  /// The camera's clock minus what it should say (seconds; positive: fast).
  final int? driftSeconds;
  final bool? ntp;

  /// The hub keeps its zone, summer time and clock in step with its own
  /// zone (ADR 0043): the zone and summer time aren't changed here then.
  final ZoneFollow? follows;

  /// Its clock is more than a minute off.
  bool get clockOff => (driftSeconds ?? 0).abs() > 60;

  /// The offset it uses now, with summer time.
  int get offsetNow =>
      utcOffsetMinutes +
      ((dstNow ?? false) && dst != null ? dst!.offsetMinutes : 0);

  Json toJson() => {
    'revision': revision,
    'utcOffsetMinutes': utcOffsetMinutes,
    'offsets': offsets.toJson(),
    if (dst case final d?) 'dst': d.toJson(),
    if (dstOffsets.isNotEmpty) 'dstOffsets': dstOffsets,
    if (hourFormat case final f?) 'hourFormat': f.wire,
    if (dateFormat case final f?) 'dateFormat': f.wire,
    if (dateFormats.isNotEmpty)
      'dateFormats': dateFormats.map((f) => f.wire).toList(),
    'localTime': localTime,
    'dstNow': ?dstNow,
    'driftSeconds': ?driftSeconds,
    'ntp': ?ntp,
    if (follows case final f?) 'follows': f.toJson(),
  };

  /// The same reading, with or without the hub's [follows].
  CameraTime following(ZoneFollow? follows) => CameraTime(
    revision: revision,
    utcOffsetMinutes: utcOffsetMinutes,
    offsets: offsets,
    localTime: localTime,
    dst: dst,
    dstOffsets: dstOffsets,
    hourFormat: hourFormat,
    dateFormat: dateFormat,
    dateFormats: dateFormats,
    dstNow: dstNow,
    driftSeconds: driftSeconds,
    ntp: ntp,
    follows: follows,
  );

  @override
  List<Object?> get props => [
    revision,
    utcOffsetMinutes,
    offsets,
    dst,
    dstOffsets,
    hourFormat,
    dateFormat,
    dateFormats,
    localTime,
    dstNow,
    driftSeconds,
    ntp,
    follows,
  ];
}

/// `PUT /v1/cameras/{id}/time`: what's left out stays.
class CameraTimePatch extends Equatable {
  const CameraTimePatch({
    required this.revision,
    this.zone,
    this.utcOffsetMinutes,
    this.dst,
    this.hourFormat,
    this.dateFormat,
  });

  factory CameraTimePatch.fromJson(Json j) => CameraTimePatch(
    revision: j['revision'] as String? ?? '',
    zone: j['zone'] as String?,
    utcOffsetMinutes: (j['utcOffsetMinutes'] as num?)?.toInt(),
    dst: j['dst'] == null ? null : Dst.fromJson(asJson(j['dst'])),
    hourFormat: CameraHourFormat.parse(j['hourFormat']),
    dateFormat: CameraDateFormat.parse(j['dateFormat']),
  );

  final String revision;

  /// An IANA time zone (`America/New_York`).
  final String? zone;
  final int? utcOffsetMinutes;
  final Dst? dst;
  final CameraHourFormat? hourFormat;
  final CameraDateFormat? dateFormat;

  Json toJson() => {
    'revision': revision,
    'zone': ?zone,
    'utcOffsetMinutes': ?utcOffsetMinutes,
    if (dst case final d?) 'dst': d.toJson(),
    if (hourFormat case final f?) 'hourFormat': f.wire,
    if (dateFormat case final f?) 'dateFormat': f.wire,
  };

  @override
  List<Object?> get props => [
    revision,
    zone,
    utcOffsetMinutes,
    dst,
    hourFormat,
    dateFormat,
  ];
}

// --------------------------------------------------------------- firmware

enum InstallState {
  sending,
  installing,
  failed;

  static InstallState parse(Object? v) =>
      InstallState.values.where((s) => s.name == v).firstOrNull ??
      InstallState.failed;
}

class FirmwareCheck extends Equatable {
  const FirmwareCheck({required this.checkedAt, this.available, this.version});

  factory FirmwareCheck.fromJson(Json j) => FirmwareCheck(
    checkedAt: parseTime(j['checkedAt']),
    available: j['available'] as bool?,
    version: j['version'] as String?,
  );

  final DateTime checkedAt;

  /// Null: the camera couldn't tell.
  final bool? available;
  final String? version;

  Json toJson() => {
    'checkedAt': formatTime(checkedAt),
    'available': ?available,
    'version': ?version,
  };

  @override
  List<Object?> get props => [checkedAt, available, version];
}

class FirmwareInstall extends Equatable {
  const FirmwareInstall({
    required this.file,
    required this.state,
    required this.since,
  });

  factory FirmwareInstall.fromJson(Json j) => FirmwareInstall(
    file: j['file'] as String? ?? '',
    state: InstallState.parse(j['state']),
    since: parseTime(j['since']),
  );

  final String file;
  final InstallState state;
  final DateTime since;

  Json toJson() => {
    'file': file,
    'state': state.name,
    'since': formatTime(since),
  };

  @override
  List<Object?> get props => [file, state, since];
}

/// `GET /v1/cameras/{id}/firmware`.
class Firmware extends Equatable {
  const Firmware({
    this.version,
    this.buildDate,
    this.hardware,
    this.model,
    this.onlineCheck = false,
    this.upload = false,
    this.fileTypes = const [],
    this.lastCheck,
    this.installing,
  });

  factory Firmware.fromJson(Json j) => Firmware(
    version: j['version'] as String?,
    buildDate: j['buildDate'] as String?,
    hardware: j['hardware'] as String?,
    model: j['model'] as String?,
    onlineCheck: j['onlineCheck'] as bool? ?? false,
    upload: j['upload'] as bool? ?? false,
    fileTypes: asStrings(j['fileTypes']),
    lastCheck: j['lastCheck'] == null
        ? null
        : FirmwareCheck.fromJson(asJson(j['lastCheck'])),
    installing: j['installing'] == null
        ? null
        : FirmwareInstall.fromJson(asJson(j['installing'])),
  );

  final String? version;
  final String? buildDate;
  final String? hardware;
  final String? model;

  /// The camera can ask its maker's servers (only when asked).
  final bool onlineCheck;

  /// It takes a firmware file through the hub.
  final bool upload;
  final List<String> fileTypes;
  final FirmwareCheck? lastCheck;
  final FirmwareInstall? installing;

  /// An install is on its way (not failed).
  bool get busy =>
      installing != null && installing!.state != InstallState.failed;

  Json toJson() => {
    'version': ?version,
    'buildDate': ?buildDate,
    'hardware': ?hardware,
    'model': ?model,
    if (onlineCheck) 'onlineCheck': true,
    if (upload) 'upload': true,
    if (fileTypes.isNotEmpty) 'fileTypes': fileTypes,
    if (lastCheck case final c?) 'lastCheck': c.toJson(),
    if (installing case final i?) 'installing': i.toJson(),
  };

  @override
  List<Object?> get props => [
    version,
    buildDate,
    hardware,
    model,
    onlineCheck,
    upload,
    fileTypes,
    lastCheck,
    installing,
  ];
}

/// `POST /v1/cameras/{id}/factory-reset`: the camera's id, typed again.
class FactoryResetRequest extends Equatable {
  const FactoryResetRequest(this.confirm);

  factory FactoryResetRequest.fromJson(Json j) =>
      FactoryResetRequest(j['confirm'] as String? ?? '');

  final String confirm;

  Json toJson() => {'confirm': confirm};

  @override
  List<Object?> get props => [confirm];
}

// ---------------------------------------------------------------- network

enum AddressMode { dhcp, static }

enum ServiceKind {
  http,
  https,
  rtsp,
  rtmp,
  onvif,
  media;

  static ServiceKind? parse(Object? v) =>
      ServiceKind.values.where((k) => k.name == v).firstOrNull;
}

class NetworkService extends Equatable {
  const NetworkService({
    required this.kind,
    required this.enabled,
    required this.port,
    this.needed = false,
    this.alwaysOn = false,
  });

  static NetworkService? fromJson(Json j) {
    final kind = ServiceKind.parse(j['kind']);
    if (kind == null) return null;
    return NetworkService(
      kind: kind,
      enabled: j['enabled'] as bool? ?? false,
      port: asInt(j['port']),
      needed: j['needed'] as bool? ?? false,
      alwaysOn: j['alwaysOn'] as bool? ?? false,
    );
  }

  final ServiceKind kind;
  final bool enabled;
  final int port;

  /// The hub reaches the camera through it: on, on its port.
  final bool needed;
  final bool alwaysOn;

  /// The owner may switch it or change its port.
  bool get editable => !needed && !alwaysOn;

  NetworkService copyWith({bool? enabled, int? port}) => NetworkService(
    kind: kind,
    enabled: enabled ?? this.enabled,
    port: port ?? this.port,
    needed: needed,
    alwaysOn: alwaysOn,
  );

  Json toJson() => {
    'kind': kind.name,
    'enabled': enabled,
    'port': port,
    if (needed) 'needed': true,
    if (alwaysOn) 'alwaysOn': true,
  };

  @override
  List<Object?> get props => [kind, enabled, port, needed, alwaysOn];
}

enum MoveState {
  following,
  moved,
  lost;

  static MoveState parse(Object? v) =>
      MoveState.values.where((s) => s.name == v).firstOrNull ?? MoveState.lost;
}

class NetworkMove extends Equatable {
  const NetworkMove({
    required this.state,
    required this.from,
    required this.since,
    this.to,
  });

  factory NetworkMove.fromJson(Json j) => NetworkMove(
    state: MoveState.parse(j['state']),
    from: j['from'] as String? ?? '',
    to: j['to'] as String?,
    since: parseTime(j['since']),
  );

  final MoveState state;
  final String from;
  final String? to;
  final DateTime since;

  Json toJson() => {
    'state': state.name,
    'from': from,
    'to': ?to,
    'since': formatTime(since),
  };

  @override
  List<Object?> get props => [state, from, to, since];
}

/// `GET /v1/cameras/{id}/network`.
class NetworkSettings extends Equatable {
  const NetworkSettings({
    required this.revision,
    required this.mode,
    required this.address,
    required this.mask,
    required this.gateway,
    required this.dnsAuto,
    required this.dnsPrimary,
    this.dnsSecondary = '',
    this.mac,
    this.link,
    this.services = const [],
    this.upnp,
    this.p2p,
    this.moving,
  });

  factory NetworkSettings.fromJson(Json j) => NetworkSettings(
    revision: j['revision'] as String? ?? '',
    mode: j['mode'] == 'static' ? AddressMode.static : AddressMode.dhcp,
    address: j['address'] as String? ?? '',
    mask: j['mask'] as String? ?? '',
    gateway: j['gateway'] as String? ?? '',
    dnsAuto: j['dnsAuto'] as bool? ?? true,
    dnsPrimary: j['dnsPrimary'] as String? ?? '',
    dnsSecondary: j['dnsSecondary'] as String? ?? '',
    mac: j['mac'] as String?,
    link: j['link'] as String?,
    services: asJsonList(j['services'])
        .map(NetworkService.fromJson)
        .whereType<NetworkService>()
        .toList(),
    upnp: j['upnp'] as bool?,
    p2p: j['p2p'] as bool?,
    moving: j['moving'] == null
        ? null
        : NetworkMove.fromJson(asJson(j['moving'])),
  );

  final String revision;
  final AddressMode mode;
  final String address;
  final String mask;
  final String gateway;
  final bool dnsAuto;
  final String dnsPrimary;
  final String dnsSecondary;
  final String? mac;
  final String? link;
  final List<NetworkService> services;
  final bool? upnp;
  final bool? p2p;
  final NetworkMove? moving;

  NetworkService? service(ServiceKind kind) =>
      services.where((s) => s.kind == kind).firstOrNull;

  Json toJson() => {
    'revision': revision,
    'mode': mode.name,
    'address': address,
    'mask': mask,
    'gateway': gateway,
    'dnsAuto': dnsAuto,
    'dnsPrimary': dnsPrimary,
    'dnsSecondary': dnsSecondary,
    'mac': ?mac,
    'link': ?link,
    'services': services.map((s) => s.toJson()).toList(),
    'upnp': ?upnp,
    'p2p': ?p2p,
    if (moving case final m?) 'moving': m.toJson(),
  };

  @override
  List<Object?> get props => [
    revision,
    mode,
    address,
    mask,
    gateway,
    dnsAuto,
    dnsPrimary,
    dnsSecondary,
    mac,
    link,
    services,
    upnp,
    p2p,
    moving,
  ];
}

class ServicePatch extends Equatable {
  const ServicePatch({required this.kind, this.enabled, this.port});

  factory ServicePatch.fromJson(Json j) => ServicePatch(
    kind: ServiceKind.parse(j['kind']) ?? ServiceKind.http,
    enabled: j['enabled'] as bool?,
    port: (j['port'] as num?)?.toInt(),
  );

  final ServiceKind kind;
  final bool? enabled;
  final int? port;

  Json toJson() => {'kind': kind.name, 'enabled': ?enabled, 'port': ?port};

  @override
  List<Object?> get props => [kind, enabled, port];
}

/// `PUT /v1/cameras/{id}/network`: what's left out stays.
class NetworkPatch extends Equatable {
  const NetworkPatch({
    required this.revision,
    this.mode,
    this.address,
    this.mask,
    this.gateway,
    this.dnsAuto,
    this.dnsPrimary,
    this.dnsSecondary,
    this.services,
    this.upnp,
    this.p2p,
  });

  factory NetworkPatch.fromJson(Json j) => NetworkPatch(
    revision: j['revision'] as String? ?? '',
    mode: switch (j['mode']) {
      'static' => AddressMode.static,
      'dhcp' => AddressMode.dhcp,
      _ => null,
    },
    address: j['address'] as String?,
    mask: j['mask'] as String?,
    gateway: j['gateway'] as String?,
    dnsAuto: j['dnsAuto'] as bool?,
    dnsPrimary: j['dnsPrimary'] as String?,
    dnsSecondary: j['dnsSecondary'] as String?,
    services: j['services'] == null
        ? null
        : asJsonList(j['services']).map(ServicePatch.fromJson).toList(),
    upnp: j['upnp'] as bool?,
    p2p: j['p2p'] as bool?,
  );

  final String revision;
  final AddressMode? mode;
  final String? address;
  final String? mask;
  final String? gateway;
  final bool? dnsAuto;
  final String? dnsPrimary;
  final String? dnsSecondary;
  final List<ServicePatch>? services;
  final bool? upnp;

  /// The maker's cloud connection (Reolink's UID/P2P), owner only, either
  /// way (2026-10-17, ADR 0043).
  final bool? p2p;

  /// The camera's address may change (the hub follows it).
  bool get moves =>
      mode != null || address != null || mask != null || gateway != null;

  Json toJson() => {
    'revision': revision,
    if (mode case final m?) 'mode': m.name,
    'address': ?address,
    'mask': ?mask,
    'gateway': ?gateway,
    'dnsAuto': ?dnsAuto,
    'dnsPrimary': ?dnsPrimary,
    'dnsSecondary': ?dnsSecondary,
    if (services case final s?) 'services': s.map((x) => x.toJson()).toList(),
    'upnp': ?upnp,
    'p2p': ?p2p,
  };

  @override
  List<Object?> get props => [
    revision,
    mode,
    address,
    mask,
    gateway,
    dnsAuto,
    dnsPrimary,
    dnsSecondary,
    services,
    upnp,
    p2p,
  ];
}

/// IPv4 checks the screens make before sending (the hub checks again).
abstract final class Ipv4 {
  static List<int>? parse(String s) {
    final parts = s.trim().split('.');
    if (parts.length != 4) return null;
    final out = <int>[];
    for (final p in parts) {
      if (p.isEmpty || p.length > 3 || (p.length > 1 && p.startsWith('0'))) {
        return null;
      }
      final n = int.tryParse(p);
      if (n == null || n > 255) return null;
      out.add(n);
    }
    return out;
  }

  static int? _bits(String s) {
    final p = parse(s);
    return p == null ? null : (p[0] << 24) | (p[1] << 16) | (p[2] << 8) | p[3];
  }

  /// The prefix of a mask whose ones are contiguous.
  static int? prefix(String mask) {
    final b = _bits(mask);
    if (b == null) return null;
    var n = 0;
    while (n < 32 && (b & (0x80000000 >> n)) != 0) {
      n++;
    }
    final rest = n == 32 ? 0 : (b << n) & 0xffffffff;
    return rest == 0 ? n : null;
  }

  /// `ip` can be a device's on `mask`'s network, with `gateway` on it too.
  static String? hostProblem(String ip, String mask, String gateway) {
    final (a, m, g) = (_bits(ip), _bits(mask), _bits(gateway));
    if (a == null) return 'address';
    final p = prefix(mask);
    if (m == null || p == null || p < 8 || p > 30) return 'mask';
    if (g == null || (a & m) != (g & m)) return 'gateway';
    final host = a & ~m & 0xffffffff;
    if (host == 0 || host == (~m & 0xffffffff)) return 'address';
    if (a == g) return 'address';
    return null;
  }
}
