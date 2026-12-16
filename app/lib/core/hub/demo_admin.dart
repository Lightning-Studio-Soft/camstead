import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// Demo camera administration and network settings, as the hub would read
/// them (contracts/hub-api.md → "Camera administration", "Advanced
/// network"). The living room is the owner's reset E1 Pro: its factory
/// login, so the demo offers "Secure this camera"; the backyard is wired,
/// with a fixed address and UPnP still on.

const _bounds = Bounds(min: 1, max: 31);

CameraUsers demoUsers(String cameraId) => CameraUsers(
  users: [
    const CameraUser(name: 'admin', level: UserLevel.admin, hub: true),
    if (cameraId == DemoHub.yardId)
      const CameraUser(name: 'family', level: UserLevel.guest),
  ],
  levels: const [UserLevel.admin, UserLevel.guest],
  nameLength: _bounds,
  passwordLength: const Bounds(min: 6, max: 31),
  factoryPassword: cameraId == DemoHub.livingId,
);

/// The US rule: second Sunday of March to the first Sunday of November.
const demoUsDst = Dst(
  enabled: true,
  offsetMinutes: 60,
  start: DstMoment(month: 3, week: 2, weekday: 0, hour: 2, minute: 0),
  end: DstMoment(month: 11, week: 1, weekday: 0, hour: 2, minute: 0),
);

/// A few zones for the demo hub, which has no time zone database: its
/// standard offset and rule.
const demoZones = <String, (int, Dst?)>{
  'America/New_York': (-300, demoUsDst),
  'America/Chicago': (-360, demoUsDst),
  'America/Denver': (-420, demoUsDst),
  'America/Los_Angeles': (-480, demoUsDst),
  'Europe/London': (
    0,
    Dst(
      enabled: true,
      offsetMinutes: 60,
      start: DstMoment(month: 3, week: 5, weekday: 0, hour: 1, minute: 0),
      end: DstMoment(month: 10, week: 5, weekday: 0, hour: 2, minute: 0),
    ),
  ),
  'Europe/Paris': (
    60,
    Dst(
      enabled: true,
      offsetMinutes: 60,
      start: DstMoment(month: 3, week: 5, weekday: 0, hour: 2, minute: 0),
      end: DstMoment(month: 10, week: 5, weekday: 0, hour: 3, minute: 0),
    ),
  ),
  'Asia/Tokyo': (540, null),
  'UTC': (0, null),
  // Camera time from the hub (ADR 0043): the demo hub's own zone, one with
  // no summer time, and one whose summer spans the new year.
  'Europe/Lisbon': (
    0,
    Dst(
      enabled: true,
      offsetMinutes: 60,
      start: DstMoment(month: 3, week: 5, weekday: 0, hour: 1, minute: 0),
      end: DstMoment(month: 10, week: 5, weekday: 0, hour: 2, minute: 0),
    ),
  ),
  'Asia/Kolkata': (330, null),
  'Australia/Sydney': (
    600,
    Dst(
      enabled: true,
      offsetMinutes: 60,
      start: DstMoment(month: 10, week: 1, weekday: 0, hour: 2, minute: 0),
      end: DstMoment(month: 4, week: 1, weekday: 0, hour: 3, minute: 0),
    ),
  ),
};

String _local(DateTime utc, int offsetMinutes) {
  final t = utc.toUtc().add(Duration(minutes: offsetMinutes));
  String two(int n) => n.toString().padLeft(2, '0');
  return '${t.year}-${two(t.month)}-${two(t.day)}T'
      '${two(t.hour)}:${two(t.minute)}:${two(t.second)}';
}

/// [now] in UTC; the backyard's clock is 3 minutes slow.
CameraTime demoTime(String cameraId, DateTime now) {
  final slow = cameraId == DemoHub.yardId;
  const offset = -300;
  // Summer time from March to October, near enough for the demo.
  final summer = now.month >= 3 && now.month <= 10;
  final shown = offset + (summer ? 60 : 0);
  final clock = slow ? now.subtract(const Duration(minutes: 3)) : now;
  return CameraTime(
    revision: 'demo-time',
    utcOffsetMinutes: offset,
    offsets: const Bounds(min: -720, max: 780),
    dst: demoUsDst,
    dstOffsets: const [60, 120],
    hourFormat: CameraHourFormat.h12,
    dateFormat: CameraDateFormat.mdy,
    dateFormats: const [
      CameraDateFormat.mdy,
      CameraDateFormat.ymd,
      CameraDateFormat.dmy,
    ],
    localTime: _local(clock, shown),
    dstNow: summer,
    driftSeconds: slow ? -180 : 0,
    ntp: !slow,
  );
}

Firmware demoFirmware(String cameraId, String? version) => Firmware(
  version: version,
  buildDate: cameraId == DemoHub.livingId ? '2412122130' : '2307101422',
  hardware: cameraId == DemoHub.livingId ? 'IPC_NT1NA45MP' : 'IPC_523128M8MP',
  onlineCheck: true,
  upload: true,
  fileTypes: const ['pak', 'paks'],
);

NetworkSettings demoNetwork(String cameraId, String host) {
  final wired = cameraId == DemoHub.yardId;
  return NetworkSettings(
    revision: 'demo-network',
    mode: wired ? AddressMode.static : AddressMode.dhcp,
    address: host,
    mask: '255.255.255.0',
    gateway: '192.168.1.1',
    dnsAuto: !wired,
    dnsPrimary: '192.168.1.1',
    dnsSecondary: wired ? '1.1.1.1' : '192.168.1.1',
    mac: wired ? '02:00:00:00:00:59' : '02:00:00:00:00:57',
    link: wired ? 'lan' : 'wifi',
    services: [
      const NetworkService(kind: ServiceKind.http, enabled: false, port: 80),
      const NetworkService(
        kind: ServiceKind.https,
        enabled: true,
        port: 443,
        needed: true,
      ),
      const NetworkService(
        kind: ServiceKind.rtsp,
        enabled: true,
        port: 554,
        needed: true,
      ),
      const NetworkService(kind: ServiceKind.rtmp, enabled: false, port: 1935),
      NetworkService(kind: ServiceKind.onvif, enabled: wired, port: 8000),
      const NetworkService(
        kind: ServiceKind.media,
        enabled: true,
        port: 9000,
        needed: true,
        alwaysOn: true,
      ),
    ],
    upnp: wired,
    p2p: true,
  );
}
