import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's Milestone XProtect system (ADR 0098), as the hub's
/// `xprotect` driver answers: its cameras as channels (`choose_channel`,
/// kind `nvr`; the disabled one listed off and refused), added with a basic
/// user or a Windows user (`DOMAIN\name`); the password `wrong` refused.
/// Ids from `…dea1` in the order added.
class DemoXprotect {
  static const firstId = 0xdea1;

  static bool isFor(AddCameraRequest r) => (r.brand ?? r.preset) == 'xprotect';

  static const _caps = CameraCapabilities(
    snapshot: true,
    audio: true,
    detections: [Detection.motion, Detection.person, Detection.vehicle],
  );
  static const _video = CameraCapabilities(
    snapshot: true,
    detections: [Detection.motion, Detection.person, Detection.vehicle],
  );

  /// The models its hardware reports, by channel.
  static const _models = {
    0: 'Bosch FLEXIDOME',
    1: 'Hanwha XNO-6080R',
    2: 'AXIS P3245-LVE',
  };

  static DeviceChannels cameras({Set<int> added = const {}}) {
    DeviceChannel c(
      int n,
      String name,
      CameraCapabilities caps, {
      bool online = true,
    }) => DeviceChannel(
      channel: n,
      name: name,
      online: online,
      added: added.contains(n),
      capabilities: caps,
    );
    return DeviceChannels(
      kind: DeviceKind.nvr,
      name: 'XProtect',
      model: 'Milestone XProtect',
      channels: [
        c(0, 'Back yard', _video, online: false),
        c(1, 'Driveway', _video),
        c(2, 'Front door', _caps),
      ],
    );
  }

  /// Cameras added here: id → channel.
  final added = <String, int>{};
  var _n = 0;

  static const _h264 = [
    StreamInfo(
      id: 'main',
      codec: 'h264',
      width: 1920,
      height: 1080,
      fps: 0,
      bitrateKbps: 0,
    ),
    StreamInfo(
      id: 'sub',
      codec: 'h264',
      width: 640,
      height: 360,
      fps: 0,
      bitrateKbps: 0,
    ),
  ];

  /// `POST /v1/cameras` for XProtect; null for any other brand.
  Result<Camera>? add(AddCameraRequest r) {
    if (!isFor(r)) return null;
    if (r.username.trim().isEmpty ||
        r.password.isEmpty ||
        r.password == 'wrong') {
      return const Err(
        AppFailure(FailureKind.cameraAuthFailed, code: 'camera_auth_failed'),
      );
    }
    final list = cameras(added: added.values.toSet());
    final n = r.channel;
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: list,
        ),
      );
    }
    final c = list.channels.where((c) => c.channel == n).firstOrNull;
    if (c == null || !c.online) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (c.added) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final id =
        '0192a8f0-0000-7000-8000-${(firstId + _n++).toRadixString(16).padLeft(12, '0')}';
    added[id] = n;
    final typed = r.name?.trim();
    return Ok(
      Camera(
        id: id,
        name: typed != null && typed.isNotEmpty ? typed : c.name,
        brand: 'xprotect',
        model: _models[n],
        host: r.host,
        status: CameraStatus.online,
        capabilities: c.capabilities,
        streams: _h264,
        activity: {for (final d in c.capabilities.detections) d: false},
      ),
    );
  }

  /// The camera is gone: it can be added again.
  void remove(String id) => added.remove(id);
}
