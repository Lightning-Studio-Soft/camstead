import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:get_it/get_it.dart';

import 'fake_phone_hub.dart';
import 'fakes.dart';

// Camera settings for three kinds of camera, as tests and goldens show them.

/// A Reolink with everything: pan and tilt, siren, floodlight, its card.
const fullCamera = Camera(
  id: DemoHub.yardId,
  name: 'Backyard',
  brand: 'reolink',
  host: '192.168.1.159',
  status: CameraStatus.online,
  capabilities: CameraCapabilities(
    ptz: PtzCapabilities(pan: true, tilt: true, presets: true, guard: true),
    siren: true,
    light: true,
    snapshot: true,
    sdCard: true,
    selfUpload: true,
    detectionSettings: true,
    privacyMasks: true,
    cameraEmail: true,
    cameraFtp: true,
    sirenSettings: true,
    lightSettings: true,
    // Camera administration and network (2026-10-17, ADR 0041).
    admin: fullAdmin,
    // Its own rules (ADR 0042).
    cameraRules: true,
    // ---- media and storage (2026-10-17): its card and sounds.
    card: true,
    sounds: true,
  ),
);

/// Users, time, firmware, restart, reset and network.
const fullAdmin = AdminCapabilities(
  users: true,
  time: true,
  firmware: true,
  restart: true,
  factoryReset: true,
  network: true,
);

/// A plain RTSP stream (the driver's capabilities: none). Nothing of its
/// own to set, and no detections for the hub to mail.
const rtspCamera = Camera(
  id: DemoHub.garageId,
  name: 'Garage',
  brand: 'rtsp',
  host: '192.168.1.160',
  status: CameraStatus.online,
  capabilities: CameraCapabilities(),
);

/// An ONVIF camera that turns to presets and reports motion, but can't
/// mail or upload by itself: the hub mails for it.
const onvifCamera = Camera(
  id: DemoHub.livingId,
  name: 'Living Room',
  brand: 'onvif',
  host: '192.0.2.157',
  status: CameraStatus.online,
  capabilities: CameraCapabilities(
    ptz: PtzCapabilities(pan: true, tilt: true, presets: true),
    snapshot: true,
    detections: [Detection.motion],
  ),
);

/// An ONVIF camera that sends H.265 and can switch to H.264 (ADR 0051):
/// presets and a home position, no settings of its own.
const h265Camera = Camera(
  id: 'cam-h265',
  name: 'Drive',
  brand: 'onvif',
  model: 'Hikvision DS-2CD2143G2-I',
  host: '192.168.1.64',
  status: CameraStatus.online,
  capabilities: CameraCapabilities(
    ptz: PtzCapabilities(pan: true, tilt: true, presets: true, guard: true),
    talk: true,
    snapshot: true,
    detections: [Detection.motion, Detection.person, Detection.vehicle],
    codecSwitch: true,
  ),
  streams: [
    StreamInfo(
      id: 'main',
      codec: 'h265',
      width: 2560,
      height: 1440,
      fps: 20,
      bitrateKbps: 4096,
    ),
  ],
);

/// A hub with [h265Camera] on it, not the demo.
class CodecHub extends FakeHubRepository {
  CodecHub({super.role})
    : super(clock: testClock, bundle: DiskBundle(), cameras: [h265Camera]);
  @override
  bool get isDemo => false;
}

/// A camera's settings as loaded from a given hub.
class SeededOnHub extends CameraSettingsCubit {
  SeededOnHub(FakeHubRepository hub, Camera camera) : super(hub, camera.id) {
    emit(CameraSettingsState(loading: false, camera: camera));
  }
}

/// A hub that isn't the demo (so the owner sees cloud recording).
class SettingsHub extends FakeHubRepository {
  SettingsHub({super.role}) : super(clock: testClock, bundle: DiskBundle());
  @override
  bool get isDemo => false;
}

/// A camera's settings as loaded, in the Outside group.
class SeededCameraSettings extends CameraSettingsCubit {
  SeededCameraSettings(Camera camera, {HubRole role = HubRole.owner})
    : super(SettingsHub(role: role), camera.id) {
    emit(
      CameraSettingsState(
        loading: false,
        camera: camera,
        groups: const [
          Group(
            id: DemoHub.outsideGroupId,
            name: 'Outside',
            cameraIds: [DemoHub.yardId, DemoHub.garageId],
          ),
        ],
      ),
    );
  }
}

/// A build with Camstead cloud (accounts, cloud recording). After
/// `registerScreenDeps`.
Future<void> registerCloudEnv() async {
  await GetIt.I.unregister<Env>();
  GetIt.I.registerSingleton<Env>(
    const Env(
      name: 'test',
      devMenu: false,
      demoLiveEvents: false,
      cloudUrl: 'https://cloud.test',
    ),
  );
}

/// "Phone only": the active hub is the one inside the app. After
/// `registerScreenDeps`.
Future<void> registerPhoneOnly() async {
  GetIt.I
    ..unregister<PhoneHub>()
    ..registerSingleton<PhoneHub>(FakePhoneHub()..hubId = 'phone-hub');
  await GetIt.I<HubSessions>().addPaired(
    PairedHub(
      id: 'phone-hub',
      name: 'Home',
      addresses: const [],
      fingerprint: fakeB64,
      publicKey: fakeB64,
      deviceId: 'd1',
      role: HubRole.owner,
      pairedAt: testNow,
    ),
    'token',
  );
}
