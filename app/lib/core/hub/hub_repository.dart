import 'dart:typed_data';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/codec_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/event_counts_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:equatable/equatable.dart';

/// How the app's link to the hub is doing.
enum HubLink {
  /// Live updates are flowing.
  online,

  /// (Re)connecting; the last data stays on screen.
  connecting,

  /// Nothing answers: away from home, or the hub is down.
  offline,

  /// The hub no longer knows this phone (it was removed).
  unauthorized,
}

/// Something changed on the hub (from the WebSocket or the link itself).
sealed class HubUpdate extends Equatable {
  const HubUpdate();
}

final class CameraUpdated extends HubUpdate {
  const CameraUpdated(this.camera);
  final Camera camera;

  @override
  List<Object?> get props => [camera];
}

/// An event started or changed. [notify] (ADR 0109): the hub says this
/// device may show it as an alert (a new event, where a push would go).
final class EventArrived extends HubUpdate {
  const EventArrived(this.event, {this.notify = false});
  final HubEvent event;
  final bool notify;

  @override
  List<Object?> get props => [event, notify];
}

/// A doorbell rang (ADR 0023): the ring sheet shows it. [quiet] in this
/// phone's quiet hours (no sound, no buzz). [notify] (ADR 0109): the hub
/// says this device may show it as an alert.
final class RingArrived extends HubUpdate {
  const RingArrived(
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
  List<Object?> get props => [event, cameraName, quiet, notify];
}

final class ModeChanged extends HubUpdate {
  const ModeChanged(this.mode);
  final ModeState mode;

  @override
  List<Object?> get props => [mode];
}

/// This phone saved what alerts it, or snoozed a camera, in this app.
final class AlertsChanged extends HubUpdate {
  const AlertsChanged(this.alerts);
  final NotificationSettings alerts;

  @override
  List<Object?> get props => [alerts];
}

/// A clip started, finished, was kept, renamed or trimmed.
final class ClipChanged extends HubUpdate {
  const ClipChanged(this.clip);
  final HubClip clip;

  @override
  List<Object?> get props => [clip];
}

/// A clip was deleted; its events keep their snapshot, lose their video.
final class ClipRemoved extends HubUpdate {
  const ClipRemoved(this.clipId);
  final String clipId;

  @override
  List<Object?> get props => [clipId];
}

/// A manual recording ended on its own: the time or size limit, a full
/// disk, privacy mode (`recordingStopped`, 2026-10-17). Its final
/// [ClipChanged] follows.
final class RecordingStopped extends HubUpdate {
  const RecordingStopped({
    required this.cameraId,
    required this.clipId,
    required this.reason,
  });
  final String cameraId;
  final String clipId;

  /// Null for a reason this app doesn't know.
  final RecordingStopReason? reason;

  @override
  List<Object?> get props => [cameraId, clipId, reason];
}

/// The groups changed (this phone's view; ADR 0009). Cameras are refetched
/// through a [Resynced] that follows.
final class GroupsChanged extends HubUpdate {
  const GroupsChanged(this.groups);
  final List<Group> groups;

  @override
  List<Object?> get props => [groups];
}

/// This phone's role, scope or guest access changed on the hub.
final class AccessChanged extends HubUpdate {
  const AccessChanged(this.device);
  final Device device;

  @override
  List<Object?> get props => [device];
}

/// Someone scanned the hub's code and asks to join (ADR 0107; owners and
/// admins hear it).
final class PairRequestArrived extends HubUpdate {
  const PairRequestArrived(this.request);
  final PairRequestInfo request;

  @override
  List<Object?> get props => [request];
}

/// A camera this app removed. The hub's live updates don't carry a
/// removal, so without it the cameras list kept showing the camera when it
/// was removed from Camera settings (v1 QA on a Mac, 2026-12-04).
final class CameraRemoved extends HubUpdate {
  const CameraRemoved(this.cameraId);
  final String cameraId;

  @override
  List<Object?> get props => [cameraId];
}

/// A request was answered (here or elsewhere), cancelled or expired.
final class PairRequestClosed extends HubUpdate {
  const PairRequestClosed(this.requestId, this.state);
  final String requestId;
  final PairRequestState state;

  @override
  List<Object?> get props => [requestId, state];
}

/// The live connection came back after a drop: refetch cameras and mode.
final class Resynced extends HubUpdate {
  const Resynced();

  @override
  List<Object?> get props => const [];
}

/// Reads this phone keeps (ADR 0120) came back different from the hub: a
/// screen showing them loads again, at once from the kept copy. Not a
/// [Resynced]: nothing reconnects.
final class ReadsRefreshed extends HubUpdate {
  const ReadsRefreshed();

  @override
  List<Object?> get props => const [];
}

/// [HubRepository.staleSince] changed: the hub stopped or started
/// answering while screens show this phone's copy of its reads.
final class StaleChanged extends HubUpdate {
  const StaleChanged(this.since);
  final DateTime? since;

  @override
  List<Object?> get props => [since];
}

final class LinkChanged extends HubUpdate {
  const LinkChanged(this.link);
  final HubLink link;

  @override
  List<Object?> get props => [link];
}

/// Where an event clip can be played from: a downloaded file (real hub) or a
/// bundled asset (demo).
sealed class ClipSource extends Equatable {
  const ClipSource();
}

final class ClipFile extends ClipSource {
  const ClipFile(this.path);
  final String path;

  @override
  List<Object?> get props => [path];
}

final class ClipAsset extends ClipSource {
  const ClipAsset(this.asset, {this.startMs = 0, this.endMs});
  final String asset;

  /// The part of the asset that is this clip (a trimmed demo clip plays a
  /// window of the bundled video; null [endMs]: to the end).
  final int startMs;
  final int? endMs;

  @override
  List<Object?> get props => [asset, startMs, endMs];
}

/// How the phone reaches a hub right now.
enum HubRoute {
  /// The home network.
  lan,

  /// The owner's VPN (Tailscale, WireGuard): away from home, direct.
  vpn,

  /// Through the helper's rendezvous (Camstead's or the owner's own).
  relay,
}

/// Everything the app asks of one hub (contracts/hub-api.md). Implemented
/// over HTTPS + WebSocket by `RealHubRepository` and in memory by
/// `FakeHubRepository` (demo mode, tests). Every call returns a [Result].
abstract interface class HubRepository {
  String get hubId;

  /// This phone's role on the hub (screens hide what it can't use).
  HubRole get role;

  /// What this phone may do with its cameras (live view, history; ADR
  /// 0042), as the hub last said; both until it says otherwise. The hub
  /// enforces it: screens only say so instead of failing.
  DevicePermissions get permissions;

  /// The cameras whose live view or history differ from [permissions]
  /// (ADR 0046), as the hub last said; none until it says otherwise.
  /// [CameraAccess.permissionsOn] reads one camera's.
  Map<String, DevicePermissions> get cameraPermissions;

  /// Demo mode: bundled pictures instead of a real hub.
  bool get isDemo;

  /// The home's free relay allowance on Camstead cloud (ADR 0015), as last
  /// heard with the ICE servers; null when Camstead's relay isn't in use.
  RelayStatus? get relay;

  /// Asks the hub for the relay status now (after a `relay_limit`), keeping
  /// the fresh ICE servers; the last known one when it can't.
  Future<RelayStatus?> refreshRelay();

  /// ICE helpers for the current route. Empty on the LAN (no internet).
  List<Map<String, dynamic>> get iceServers;

  /// [iceServers] for a live view opened now, once the last route and the
  /// saved relay credentials are read (a cold start).
  Future<List<Map<String, dynamic>>> liveIceServers();

  /// Screens show this phone's copy of the hub's reads because the hub
  /// doesn't answer (ADR 0120): when the oldest of them was fresh. Null
  /// while the hub answers, or when nothing kept was shown.
  DateTime? get staleSince;

  /// When the hub last answered this phone, kept across launches by its
  /// saved reads (ADR 0121). Null when it never has.
  DateTime? get lastSeen;

  /// The hub runs inside this app (Phone only, Use as hub): always on
  /// loopback, so there is no link to speak of (ADR 0121).
  bool get onDevice;

  HubLink get link;

  /// How the phone reaches the hub now (home network, VPN or helper).
  HubRoute get route;

  /// Away from home: through the owner's VPN or the helper's rendezvous.
  bool get isRemote;

  /// Camera, event and mode changes plus link changes. Broadcast.
  Stream<HubUpdate> get updates;

  /// Starts live updates (idempotent).
  void connect();

  /// The app came back to the foreground: reconnect now if waiting.
  void nudge();

  /// Someone is waiting (an alert's tap, the app just back in front): reach
  /// the hub through the home network and the helper at the same time and
  /// take the first that answers, rather than the home network's timeouts
  /// first (a phone that just left home). A session through the helper that
  /// went quiet while the phone slept is checked. Actions wait for the race
  /// (ADR 0125). The helper starts [helperAfter] later.
  void hurry({Duration helperAfter = Duration.zero});

  /// The home network's head start when nobody tapped an alert, so a phone
  /// at home opens no session through the helper.
  static const homeHeadStart = Duration(milliseconds: 400);

  /// The phone's network changed (ADR 0048). At home: the hub's address
  /// is checked, and the link reconnects at once if it doesn't answer (a
  /// phone that left the Wi-Fi would keep a dead link until two pings are
  /// missed). Away: as [nudge], home is tried, and a working remote
  /// session stays until it answers.
  void networkChanged();

  Future<Result<HubInfo>> hub();
  Future<Result<HubInfo>> renameHub(String name);

  Future<Result<List<Camera>>> cameras();
  Future<Result<Camera>> camera(String id);
  Future<Result<Camera>> addCamera(AddCameraRequest request);
  Future<Result<Camera>> renameCamera(String id, String name);

  /// The camera's password given again (`PUT …/password`, ADR 0044): kept
  /// only once the camera takes it (`camera_auth_failed` otherwise).
  /// [cloudPassword]: a Tapo camera's TP-Link password (ADR 0059). A Ring
  /// camera signs in to its account again (ADR 0061): its password, then
  /// with the [makerCode] the account sent (`maker_code_needed`,
  /// `maker_code_wrong`). A Google Nest camera (ADR 0064): an empty
  /// [password] with [oauth] asks for Google's consent page
  /// (`maker_consent_needed`), then [oauth]'s `code` signs it in again. A
  /// Wyze camera (ADR 0070) gives its developer API key again too
  /// ([makerKey]).
  Future<Result<Camera>> setCameraPassword(
    String id,
    String password, {
    String? cloudPassword,
    String? makerCode,
    OAuthSignIn? oauth,
    MakerApiKey? makerKey,
  });

  /// Video through the maker's cloud for a Ring camera (`PUT
  /// …/cloud-video`, ADR 0061): [on] lets the hub fetch its video from the
  /// maker's servers; off ("Not now") stops it and isn't asked again.
  Future<Result<Camera>> setCloudVideo(String id, {required bool on});

  /// The owner trusts the certificate an RTSPS camera offers now (`POST
  /// …/certificate`, ADR 0055): [fingerprint] is its
  /// `certificateChanged.offered` (`certificate_changed` when it changed
  /// again meanwhile).
  Future<Result<Camera>> acceptCertificate(String id, String fingerprint);
  Future<Result<void>> removeCamera(String id);
  Future<Result<CameraSettings>> cameraSettings(String id, String section);
  Future<Result<CameraSettings>> setCameraSetting(
    String id,
    String section,
    SettingPatch patch,
  );

  // Detection settings and privacy masks (contracts/hub-api.md). Owners
  // and admins read them; only the owner writes. A failed write may still
  // have reached the camera: reload, never replay it.
  Future<Result<DetectionSettings>> detection(String cameraId);
  Future<Result<DetectionSettings>> setDetection(
    String cameraId,
    DetectionPatch patch,
  );
  Future<Result<PrivacyMasks>> privacyMasks(String cameraId);
  Future<Result<PrivacyMasks>> setPrivacyMasks(
    String cameraId,
    PrivacyMasksPatch patch,
  );

  // The hub's own zones on any camera (ADR 0112): owners and admins read,
  // only the owner writes; a failed write may have landed: reload.
  Future<Result<HubZones>> hubZones(String cameraId);
  Future<Result<HubZones>> setHubZones(String cameraId, HubZonesPatch patch);

  // Email alerts and FTP uploads (contracts/hub-api.md). The camera's own:
  // owners and admins read, only the owner writes or sends a test. The
  // hub's own mail is the owner's alone. Passwords never come back; a
  // failed write may still have landed: reload, never replay it.
  Future<Result<CameraEmail>> cameraEmail(String cameraId);
  Future<Result<CameraEmail>> setCameraEmail(
    String cameraId,
    CameraEmailPatch patch,
  );
  Future<Result<TestOutcome>> testCameraEmail(String cameraId);
  Future<Result<CameraFtp>> cameraFtp(String cameraId);
  Future<Result<CameraFtp>> setCameraFtp(String cameraId, CameraFtpPatch patch);
  Future<Result<TestOutcome>> testCameraFtp(String cameraId);
  Future<Result<HubEmail>> hubEmail();
  Future<Result<HubEmail>> setHubEmail(HubEmailRequest request);
  Future<Result<TestOutcome>> testHubEmail();
  // PTZ presets, guard, patrol, calibration; siren and light settings
  // (contracts/hub-api.md, 2026-10-17). Members read the presets; owners
  // and admins change everything. A failed write may still have reached
  // the camera: reload, never replay it.
  Future<Result<PtzPresets>> ptzPresets(String cameraId);

  /// Saves where the camera points now as a new preset.
  Future<Result<PtzPreset>> savePtzPreset(String cameraId, String name);

  /// The camera turns to the preset first (Reolink saves a name with the
  /// position it's at).
  Future<Result<PtzPreset>> renamePtzPreset(
    String cameraId,
    int presetId,
    String name,
  );
  Future<Result<void>> deletePtzPreset(String cameraId, int presetId);
  Future<Result<PtzGuard>> ptzGuard(String cameraId);
  Future<Result<PtzGuard>> setPtzGuard(String cameraId, GuardPatch patch);
  Future<Result<PtzPatrol>> ptzPatrol(String cameraId);
  Future<Result<PtzPatrol>> setPtzPatrol(String cameraId, PatrolPatch patch);

  /// The camera turns to its limits and back.
  Future<Result<void>> calibratePtz(String cameraId);

  /// Never sounds the siren.
  Future<Result<SirenSettings>> sirenSettings(String cameraId);
  Future<Result<SirenSettings>> setSirenSettings(
    String cameraId,
    SirenPatch patch,
  );

  /// Sound alerts the hub hears itself (ADR 0117); an older hub: not found.
  Future<Result<SoundDetection>> soundDetection(String cameraId);
  Future<Result<SoundDetection>> setSoundDetection(
    String cameraId,
    SoundDetectionPatch patch,
  );

  /// Whether the hub's AI looks at this camera (ADR 0113); an older hub:
  /// not found.
  Future<Result<CameraAi>> cameraAi(String cameraId);

  /// [describe] only from the owner; left out, it stays as it was.
  Future<Result<CameraAi>> setCameraAi(
    String cameraId, {
    required bool on,
    AiDescribe? describe,
  });
  Future<Result<LightSettings>> lightSettings(String cameraId);
  Future<Result<LightSettings>> setLightSettings(
    String cameraId,
    LightSettingsPatch patch,
  );

  // ---- media and storage (2026-10-17; media_dto.dart). Owners and admins
  // read and change; only the owner formats. A failed write may still have
  // reached the camera: reload, never replay it. Nothing here plays a sound.
  Future<Result<CameraCard>> cameraCard(String cameraId);
  Future<Result<CameraCard>> setCameraCard(String cameraId, CardPatch patch);

  /// Erases every recording on the card; answers once it's mounted again
  /// (minutes). `camera_offline`: it may still be formatting.
  Future<Result<CameraCard>> formatCameraCard(
    String cameraId,
    FormatRequest request,
  );
  Future<Result<CameraSounds>> cameraSounds(String cameraId);
  Future<Result<CameraSounds>> setCameraSounds(
    String cameraId,
    SoundsPatch patch,
  );

  // ---- the camera's video codec (2026-10-18, ADR 0051; codec_dto.dart).
  // Owners and admins read; only the owner switches. The hub restarts the
  // camera's streams and sends the camera again a moment later.
  Future<Result<CameraCodec>> videoCodec(String cameraId);

  /// Every H.265 encoder that can switches to [codec] (`h264`).
  Future<Result<CameraCodec>> setVideoCodec(
    String cameraId, {
    String codec = VideoCodecs.h264,
  });

  // ---- Camera administration and advanced network (2026-10-17, ADR 0041;
  // admin_dto.dart). Owners and admins read; only the owner writes. A
  // failed write may still have reached the camera: reload, never replay
  // it. Passwords go to the hub and are never read back.
  Future<Result<CameraUsers>> cameraUsers(String cameraId);
  Future<Result<CameraUsers>> addCameraUser(
    String cameraId,
    NewCameraUser user,
  );
  Future<Result<void>> setCameraUserPassword(
    String cameraId,
    String name,
    String password,
  );
  Future<Result<CameraUsers>> deleteCameraUser(String cameraId, String name);

  /// "Secure this camera": a strong password the hub makes, sets, checks
  /// and keeps; nobody sees it.
  Future<Result<CameraUsers>> secureCamera(String cameraId);
  Future<Result<CameraTime>> cameraTime(String cameraId);
  Future<Result<CameraTime>> setCameraTime(
    String cameraId,
    CameraTimePatch patch,
  );

  /// The camera's clock from the hub's.
  Future<Result<CameraTime>> syncCameraTime(String cameraId);
  Future<Result<Firmware>> firmware(String cameraId);

  /// The camera asks its maker's servers; nothing is installed.
  Future<Result<FirmwareCheck>> checkFirmware(String cameraId);

  /// Sends a firmware file; the camera installs it and restarts.
  Future<Result<Firmware>> installFirmware(
    String cameraId,
    String name,
    Uint8List file,
  );
  Future<Result<void>> restartCamera(String cameraId);

  /// Factory settings; the hub removes the camera afterwards.
  Future<Result<void>> factoryResetCamera(String cameraId);
  Future<Result<NetworkSettings>> cameraNetwork(String cameraId);
  Future<Result<NetworkSettings>> setCameraNetwork(
    String cameraId,
    NetworkPatch patch,
  );

  /// The hub looks for the camera now (it moved).
  Future<Result<NetworkMove>> locateCamera(String cameraId);

  // ---- The camera's Wi-Fi (2026-10-18, ADR 0045; wifi_dto.dart). Owners
  // and admins read; only the owner switches. A switch that failed may
  // still have reached the camera: reload, never repeat it. The password
  // goes to the hub and is never read back.
  Future<Result<CameraWifi>> cameraWifi(String cameraId);

  /// The networks the camera sees now (`CameraWifi.canScan`).
  Future<Result<WifiNetworks>> cameraWifiNetworks(String cameraId);

  /// Switches the camera to another network; answers once it took it
  /// (`change.state` switching), and [cameraWifi] says how it ends.
  Future<Result<CameraWifi>> changeCameraWifi(
    String cameraId,
    WifiChange change,
  );

  // ---- Camera time from the hub (2026-10-17, ADR 0043; hub_time_dto.dart).
  // Owners and admins read; only the owner changes them. An older hub
  // without it answers unsupported.
  Future<Result<HubTime>> hubTime();
  Future<Result<HubTime>> setHubTime(HubTimePatch patch);

  // ---- The camera's own rules (2026-10-17, ADR 0042; camera_rules_dto.dart).
  // Owners and admins read; only the owner switches. A failed switch may
  // still have reached the camera: reload, never replay it.
  Future<Result<CameraRules>> cameraRules(String cameraId);
  Future<Result<CameraRules>> setCameraRule(
    String cameraId,
    int ruleId, {
    required bool enabled,
  });

  Future<Result<List<DiscoveredDevice>>> discover();

  /// The hub's brand presets (`GET /v1/catalog`, ADR 0052); owners and
  /// admins. An older hub without it answers not found.
  Future<Result<CatalogResponse>> catalog();

  /// Latest frame as JPEG (`stream`: `sub` or `main`).
  Future<Result<Uint8List>> snapshot(String cameraId, {String stream = 'sub'});
  Future<Result<void>> ptz(String cameraId, PtzRequest request);
  Future<Result<void>> siren(String cameraId, SirenRequest request);

  /// Privacy mode; answers with the camera as the hub reports it afterwards.
  /// A mutation: never retried after a lost response.
  Future<Result<Camera>> setPrivacy(String cameraId, {required bool on});

  /// The floodlight, when `capabilities.light`.
  Future<Result<LightState>> light(String cameraId);

  /// Switch or dim it; answers with the state read back. Not retried.
  Future<Result<LightState>> setLight(String cameraId, LightRequest request);

  Future<Result<LiveAnswer>> startLive(String cameraId, LiveOffer offer);
  Future<Result<void>> stopLive(String sessionId);
  Future<Result<void>> startTalk(String sessionId);
  Future<Result<void>> keepTalkAlive(String sessionId);
  Future<Result<void>> stopTalk(String sessionId);
  Future<Result<ManualRecording>> recording(String cameraId);
  Future<Result<ManualRecording>> startRecording(
    String cameraId,
    String stream,
  );
  Future<Result<ManualRecording>> stopRecording(String cameraId, String clipId);

  Future<Result<EventPage>> events({
    String? cameraId,
    String? kind,
    String? before,
    int limit = 50,
  });

  /// One event as it is now (`GET /v1/events/{id}`): an alert carried it
  /// as it started, before its end, picture and clip. Scoped like [events];
  /// an older hub answers `405`.
  Future<Result<HubEvent>> event(String eventId);

  /// Events per camera and kind from [since] to [until], the last 24 hours
  /// without them (ADR 0123). Owners and admins; an older hub answers
  /// `notFound` or `405`.
  Future<Result<EventCounts>> eventCounts({DateTime? since, DateTime? until});
  Future<Result<Uint8List>> eventSnapshot(String eventId);

  /// Events by what their picture shows (ADR 0113): by picture with the
  /// hub's search model, else by the AI's words. Scoped like [events].
  Future<Result<EventSearch>> searchEvents(
    String words, {
    String? cameraId,
    int limit = 50,
  });

  // The hub's free local AI (ADR 0113): owners and admins read, only the
  // owner switches; turning a task on downloads its model on the hub.
  Future<Result<AiStatus>> ai();
  Future<Result<AiStatus>> setAi(AiPatch patch);

  /// The owner's yes to Cloud AI on the hub itself (ADR 0116, 2026-12-10):
  /// any role reads, only the owner switches. An older hub answers
  /// `notFound` (it sends whenever the cloud says so).
  Future<Result<CloudAiSwitch>> cloudAi();
  Future<Result<CloudAiSwitch>> setCloudAi({required bool on});

  /// The event's clip (`GET /v1/events/{id}/clip`), fetched through the
  /// pinned client into a local file: platform video players can't pin
  /// certificates. Finished events are cached; ongoing ones re-fetched.
  Future<Result<ClipSource>> eventClip(HubEvent event);
  Future<Result<void>> deleteEvent(String eventId);

  /// History videos (contracts/hub-api.md → Clips).
  Future<Result<ClipPage>> clips({
    String? cameraId,
    String? kind,
    bool? kept,
    String? before,
    int limit = 50,
  });
  Future<Result<HubClip>> clip(String clipId);

  /// The clip's poster frame (`GET /v1/clips/{id}/thumbnail`).
  Future<Result<Uint8List>> clipThumbnail(String clipId);

  /// The clip's video, fetched through the pinned client into a cache file
  /// keyed by id and size (a recording clip is fetched again each time).
  /// [onProgress] gets 0–1 while it downloads.
  Future<Result<ClipSource>> clipVideo(
    HubClip clip, {
    void Function(double progress)? onProgress,
  });

  /// Days of a month (camera-local) with recordings on the SD card;
  /// [stream] `main` lists the card's HD files.
  Future<Result<List<int>>> recordingDays(
    String cameraId,
    DateTime month, {
    StreamKind stream = StreamKind.sub,
  });

  /// A day's recordings on the camera's SD card (camera-local [day]).
  Future<Result<List<Recording>>> recordings(
    String cameraId,
    DateTime day, {
    StreamKind stream = StreamKind.sub,
  });

  /// When the camera records to its card, per trigger (owner, admin;
  /// 2026-10-17). A failed write may still have landed: reload, never
  /// replay it.
  Future<Result<SdSchedule>> sdSchedule(String cameraId);
  Future<Result<SdSchedule>> setSdSchedule(
    String cameraId,
    SdSchedulePatch patch,
  );

  /// A recording, fetched through the pinned client into a cache file.
  Future<Result<ClipSource>> recordingVideo(
    String cameraId,
    Recording recording, {
    void Function(double progress)? onProgress,
  });

  Future<Result<HubClip>> updateClip(String clipId, ClipPatch patch);
  Future<Result<HubClip>> trimClip(String clipId, TrimRequest request);
  Future<Result<void>> deleteClip(String clipId);
  Future<Result<Storage>> storage();

  /// Where clips are copied (owner only). Saving tests the target first.
  Future<Result<StorageTarget>> storageTarget();
  Future<Result<StorageTarget>> setStorageTarget(StorageTarget target);

  /// Cloud recording on this hub (contracts/hub-api.md → Cloud recording):
  /// what each camera in this phone's scope uploads, and what the hub
  /// measured for the plan builder's price.
  Future<Result<CloudRecording>> cloudRecording();

  /// Makes the hub ask the cloud now (owner), after a plan changed.
  Future<Result<CloudRecording>> refreshCloudRecording();

  /// Days of a month (hub-local) with cloud clips.
  Future<Result<List<int>>> cloudClipDays(String cameraId, DateTime month);

  /// A day's cloud clips (hub-local [day]), newest first.
  Future<Result<List<CloudClip>>> cloudClips(String cameraId, DateTime day);

  /// A cloud clip's video (the hub decrypts it), fetched through the pinned
  /// client into a cache file. [onProgress] gets 0–1 while it downloads.
  Future<Result<ClipSource>> cloudClipVideo(
    String cameraId,
    CloudClip clip, {
    void Function(double progress)? onProgress,
  });

  /// The account's clip keys for the hub inside the app (owner; ADR 0035):
  /// it opens cloud clips sealed with them (`CSA1`) and keeps them in memory
  /// only, so they're sent again whenever it starts. A clip whose key it
  /// lacks answers `409 needs_key` ([NeedsKey] in the failure's detail).
  Future<Result<void>> setCloudRecordingKeys(CloudRecordingKeys keys);

  /// How the hub is reached away from home (owner; ADR 0014).
  Future<Result<CloudSettings>> cloudSettings();

  /// The owner's choice; takes effect on the hub at once.
  Future<Result<CloudSettings>> setCloud(CloudRequest request);

  /// Alerts through Camstead cloud (the hub inside the app, ADR 0018):
  /// cameras post their own alerts there, and the cloud pushes them.
  Future<Result<CloudAlerts>> cloudAlerts();

  /// The owner switches them on or off; answers once every camera is set
  /// up (or failed, and is tried again by the hub).
  Future<Result<CloudAlerts>> setCloudAlerts({required bool enabled});

  /// The hub's link to its owner's Camstead account (owner;
  /// contracts/homes.md §1).
  Future<Result<AccountLink>> accountLink();

  /// Links the hub with a ticket from the cloud; the hub pins the cloud's
  /// keys for rejoining.
  Future<Result<AccountLink>> linkAccount(String ticket);
  Future<Result<void>> unlinkAccount();

  /// Whose phone this is, as the hub knows it (any role; contracts/homes.md
  /// §1a). `notFound` from an older hub.
  Future<Result<MyAccount>> myAccount();

  /// Tells the hub whose phone this is, with a member ticket from the
  /// cloud: that account can rejoin as what this phone is (ADR 0126).
  Future<Result<MyAccount>> giveMyAccount(String ticket);

  /// Approves a request to join (owners and admins): the hub makes an
  /// invite scoped to the claimed camera and leaves it, sealed, with the
  /// cloud (homes.md §3).
  Future<Result<void>> approveJoin(String requestId, JoinApproval approval);

  /// Encrypted backup to Camstead cloud (owner, Plus; homes.md §4).
  Future<Result<BackupSettings>> backup();

  /// Answers after the first upload when turning it on.
  Future<Result<BackupSettings>> setBackup(BackupRequest request);
  Future<Result<BackupSettings>> backupNow();

  /// Restores a backup onto this fresh hub (no cameras). The hub then
  /// restarts with the backed-up identity; the answer is this phone's
  /// pairing with it. A mutation: never retried.
  Future<Result<RestoreResponse>> restore(RestoreRequest request);

  /// The key the hub seals alert history with (owners and admins; §6).
  Future<Result<HistoryAccess>> historyAccess();

  Future<Result<ModeState>> mode();
  Future<Result<ModeState>> setMode(HubMode mode);

  /// Automatic Home/Away; saving is owner-only and applies at once.
  Future<Result<ModeAutomation>> automation();
  Future<Result<ModeAutomation>> setAutomation(ModeAutomation automation);

  /// This phone is home, away, or (null) stops sharing its presence.
  Future<Result<void>> setPresence({required bool? home});

  /// A test alert to this phone only (the setup guide's "Send test"):
  /// how many went (0 when it has no push address yet).
  Future<Result<int>> sendTestAlert();

  /// The activity log, newest first (owner only).
  Future<Result<AuditPage>> audit({String? before, int limit = 50});

  Future<Result<List<Device>>> devices();

  /// This phone as the hub sees it: role, scope and guest access. Learning
  /// a new role here updates [role].
  Future<Result<Device>> currentDevice();

  /// Changes someone's role, scope or guest access (owners and admins).
  Future<Result<Device>> updateDevice(String deviceId, DeviceAccessPatch patch);
  Future<Result<void>> removeDevice(String deviceId);

  /// A one-time link that gives a role and a scope (owners and admins).
  Future<Result<PairingCode>> createInvite(InviteRequest request);
  Future<Result<PairingCode>> createPairingCode();

  // ---- Access requests (ADR 0107; owners and admins) ----------------------

  /// Phones that scanned the hub's code and wait, oldest first.
  Future<Result<List<PairRequestInfo>>> pairRequests();

  /// Let one in with what an invite gives (its `expiresInMinutes` is
  /// unused). `409 request_closed` when it was answered, cancelled or
  /// expired meanwhile.
  Future<Result<Device>> approvePairRequest(
    String requestId,
    InviteRequest access,
  );
  Future<Result<void>> denyPairRequest(String requestId);

  /// Camera groups, in the owner's order (ADR 0009).
  Future<Result<List<Group>>> groups();
  Future<Result<Group>> createGroup(GroupRequest request);
  Future<Result<Group>> updateGroup(String groupId, GroupRequest request);
  Future<Result<void>> deleteGroup(String groupId);
  Future<Result<List<Group>>> reorderGroups(List<String> groupIds);
  Future<Result<void>> registerPush(PushRegistration registration);

  /// What this phone hears about from this hub (`/v1/devices/current/notifications`).
  Future<Result<NotificationSettings>> notificationSettings();
  Future<Result<NotificationSettings>> setNotificationSettings(
    NotificationSettings settings,
  );

  /// Holds a camera's alerts on this phone for [minutes] (0 ends it); rings
  /// still come. An older hub answers 404.
  Future<Result<NotificationSettings>> snoozeAlerts(
    String cameraId, {
    required int minutes,
  });

  // ---- Recording to the hub and the timeline (ADR 0036) -------------------

  /// A camera's recording to the hub: off, events, 24/7 or a schedule, its
  /// stream and days kept, and what it's doing now (owner, admin).
  Future<Result<LocalRecording>> localRecording(String cameraId);
  Future<Result<LocalRecording>> setLocalRecording(
    String cameraId,
    LocalRecordingPlan plan,
  );

  /// One camera's day ([day]: the hub's local date) from [sources]: event
  /// clips, manual recordings, continuous runs and gaps on the hub, the SD
  /// card's recordings, cloud clips. The card is slow (a search pauses some
  /// cameras' video): ask for it on its own.
  Future<Result<Timeline>> timeline(
    String cameraId,
    DateTime day, {
    Set<TimelineSource> sources = const {
      TimelineSource.hub,
      TimelineSource.cloud,
      TimelineSource.sd,
    },
  });

  /// Continuous segments in order, the first one holding [at] (or the next
  /// one after it); each plays with [clipVideo].
  Future<Result<List<HubClip>>> segments(
    String cameraId,
    DateTime at, {
    int limit = 5,
  });

  // ---- Automations (ADR 0038, contracts/hub-api.md → "Automations") --------
  // Owners and admins. A lost reply to a write may still mean it ran:
  // reload, never replay it.

  /// Every rule, and whether MQTT and the hub's email can be used.
  Future<Result<AutomationList>> automations();
  Future<Result<Automation>> createAutomation(AutomationRequest request);
  Future<Result<Automation>> updateAutomation(
    String id,
    AutomationRequest request,
  );
  Future<Result<Automation>> setAutomationEnabled(
    String id, {
    required bool enabled,
  });
  Future<Result<void>> deleteAutomation(String id);

  /// Runs the steps now (never the siren); answers when they're done.
  Future<Result<AutomationRun>> testAutomation(String id);

  // ---- Time lapse (ADR 0039, contracts/hub-api.md → "Time lapse") ----------

  Future<Result<Timelapse>> timelapse(String cameraId);
  Future<Result<Timelapse>> setTimelapse(
    String cameraId,
    TimelapseSettings settings,
  );
  Future<Result<Timelapse>> startTimelapse(String cameraId);
  Future<Result<Timelapse>> stopTimelapse(String cameraId);

  // ---- Exporting continuous video (2026-10-17) -----------------------------

  /// Asks the hub to join a camera's minutes between `from` and `to` (at
  /// most an hour) into one MP4. A mutation: never retried.
  Future<Result<VideoExport>> createExport(
    String cameraId,
    ExportRequest request,
  );

  /// Where it is (poll while `preparing`).
  Future<Result<VideoExport>> export(String exportId);

  /// The ready export's video in a local file, fetched in parts when it's
  /// large. [onProgress] gets 0–1.
  Future<Result<ClipSource>> exportVideo(
    VideoExport export, {
    void Function(double progress)? onProgress,
  });

  /// Lets the hub drop its copy.
  Future<Result<void>> deleteExport(String exportId);

  Future<void> dispose();
}

/// Live view and history camera by camera (ADR 0046).
extension CameraAccess on HubRepository {
  /// What this phone may do with [cameraId]: that camera's own, else
  /// [HubRepository.permissions].
  DevicePermissions permissionsOn(String cameraId) =>
      cameraPermissions[cameraId] ?? permissions;

  /// History on at least one camera (the hub then lists only those).
  bool get historyAnywhere =>
      permissions.history || cameraPermissions.values.any((p) => p.history);
}
