import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// Nights, 22:00 to 07:00, every day (Sunday 00:00 first).
final String demoNights = [
  for (var h = 0; h < weekHours; h++)
    if (h % 24 >= 22 || h % 24 < 7) '1' else '0',
].join();

/// The demo cameras' own email, as the E1 Pro shows it: masked login and
/// recipients, the picture attached, at most one mail every 5 minutes.
CameraEmail demoCameraEmail(String cameraId) {
  final yard = cameraId == DemoHub.yardId;
  return CameraEmail(
    revision: 'demo-email-0',
    enabled: true,
    server: 'smtp.example.com',
    port: 587,
    tls: true,
    username: 'ca**ra@example.com',
    hasPassword: true,
    senderName: yard ? 'Backyard' : 'Living Room',
    recipients: const ['m***e@example.com', '', ''],
    attachment: EmailAttachment.picture,
    attachments: const [
      EmailAttachment.none,
      EmailAttachment.picture,
      EmailAttachment.video,
    ],
    intervalSeconds: 300,
    intervals: const [30, 60, 300, 600, 1800],
    schedule: [
      AlarmWeek(trigger: Trigger.motion, hours: demoNights),
      AlarmWeek.always(Trigger.person),
      if (yard) AlarmWeek.never(Trigger.vehicle),
      AlarmWeek.never(Trigger.pet),
    ],
    masked: true,
  );
}

/// The demo cameras' own FTP: off, nothing set yet, like a camera after a
/// reset ([cloudRecording]: Camstead's cloud recording holds it).
CameraFtp demoCameraFtp(
  String cameraId, {
  bool cloudRecording = false,
  CameraFtp? from,
}) {
  final yard = cameraId == DemoHub.yardId;
  final base =
      from ??
      CameraFtp(
        revision: 'demo-ftp-0',
        enabled: false,
        server: '',
        port: 21,
        security: FtpSecurity.ftps,
        securities: const [FtpSecurity.ftp, FtpSecurity.ftps],
        transfer: FtpTransfer.auto,
        anonymous: false,
        username: '',
        hasPassword: false,
        folder: '',
        stream: 'sub',
        streams: const ['main', 'sub'],
        content: FtpContent.video,
        contents: const [
          FtpContent.videoAndPictures,
          FtpContent.video,
          FtpContent.pictures,
        ],
        pictureIntervalSeconds: 60,
        pictureIntervals: const [2, 5, 10, 15, 30, 60, 300, 600, 1800],
        schedule: [
          AlarmWeek.always(Trigger.motion),
          AlarmWeek.always(Trigger.person),
          if (yard) AlarmWeek.never(Trigger.vehicle),
          AlarmWeek.never(Trigger.pet),
          AlarmWeek.never(Trigger.timer),
        ],
        masked: true,
      );
  if (!cloudRecording) return base;
  return CameraFtp(
    revision: 'demo-ftp-cloud',
    enabled: true,
    server: 'ftps.mycamstead.com',
    port: 21,
    security: FtpSecurity.ftps,
    securities: base.securities,
    transfer: FtpTransfer.passive,
    anonymous: false,
    username: 'c0**cd',
    hasPassword: true,
    folder: '',
    stream: 'sub',
    streams: base.streams,
    content: FtpContent.videoAndPictures,
    contents: base.contents,
    pictureIntervalSeconds: 1800,
    pictureIntervals: base.pictureIntervals,
    schedule: [
      for (final w in base.schedule)
        if (w.trigger == Trigger.timer)
          AlarmWeek.always(Trigger.timer)
        else
          AlarmWeek.never(w.trigger),
    ],
    masked: true,
    cloudRecording: true,
  );
}

/// The demo hub's own mail: set up, for the doorbell (it can't mail by
/// itself).
HubEmail demoHubEmail() => const HubEmail(
  available: true,
  enabled: true,
  server: 'smtp.example.com',
  port: 465,
  security: SmtpSecurity.tls,
  username: 'hub@example.com',
  hasPassword: true,
  from: 'hub@example.com',
  recipients: ['me@example.com'],
  intervalSeconds: 300,
  picture: true,
  cameras: [
    HubEmailCamera(
      cameraId: DemoHub.doorId,
      kinds: [Detection.person, Detection.visitor],
    ),
  ],
);

/// What the demo hub answers to [r] (its password kept unless replaced).
HubEmail demoHubEmailFrom(HubEmailRequest r, HubEmail current) => HubEmail(
  available: current.available,
  enabled: r.enabled,
  server: r.server,
  port: r.port,
  security: r.security,
  username: r.username,
  hasPassword: r.password == null
      ? current.hasPassword
      : r.password!.isNotEmpty,
  from: r.from,
  recipients: r.recipients,
  intervalSeconds: r.intervalSeconds,
  picture: r.picture,
  quietHours: r.quietHours,
  cameras: r.cameras,
  lastSentAt: current.lastSentAt,
  lastError: current.lastError,
);
