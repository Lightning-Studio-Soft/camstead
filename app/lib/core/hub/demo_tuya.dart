import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's Tuya cloud project (ADR 0067), as the hub's `tuya`
/// driver answers: the project's Access ID and Access Secret list the
/// cameras of the Smart Life account linked to it (`choose_channel`, kind
/// `account`), each then added with its channel. Never a code. The secret
/// [wrongSecret] is refused (`camera_auth_failed`); the Access ID
/// [unlinkedId] is a project with no account linked (`not_in_account`).
class DemoTuya {
  /// The camera and the doorbell, once added.
  static const cameraId = '0192a8f0-0000-7000-8000-00000000dca1';
  static const doorId = '0192a8f0-0000-7000-8000-00000000dca2';

  /// The project's host on the hub (`tuya-` and 12 hex digits of its
  /// Access ID's SHA-256), the same for every camera of the project.
  static const host = 'tuya-1047dc7f22c2';

  /// The demo's made-up Access ID, and the one with no account linked.
  static const accessId = 'demoaccessid00000001';
  static const unlinkedId = 'unlinked';
  static const wrongSecret = 'wrong';

  static const authFailed = AppFailure(
    FailureKind.cameraAuthFailed,
    code: 'camera_auth_failed',
  );
  static const notInAccount = AppFailure(
    FailureKind.unknown,
    code: 'not_in_account',
    status: 409,
  );

  /// A wired camera through Tuya's cloud: no live picture, no talk.
  static const camera = CameraCapabilities(
    audio: true,
    detections: [Detection.motion, Detection.person],
    cloudVideo: 'tuya',
  );

  /// A battery video doorbell: each view wakes it.
  static const doorbell = CameraCapabilities(
    audio: true,
    detections: [Detection.motion, Detection.person, Detection.visitor],
    battery: true,
    cloudVideo: 'tuya',
  );

  /// The channels added so far, by camera id.
  final added = <String, int>{};

  static DeviceChannels account({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.account,
    name: 'Tuya',
    channels: [
      DeviceChannel(
        channel: 0,
        name: 'Garage',
        online: true,
        model: 'Smart Camera',
        added: added.contains(0),
        capabilities: camera,
      ),
      DeviceChannel(
        channel: 1,
        name: 'Front Door',
        online: true,
        model: 'Video Doorbell',
        added: added.contains(1),
        capabilities: doorbell,
      ),
    ],
  );

  /// `POST /v1/cameras` for the brand `tuya` or the preset `tuya-cloud`.
  Result<Camera> add(AddCameraRequest request) {
    final id = request.username.trim();
    if (id.isEmpty || request.password.isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    if (request.password == wrongSecret) return const Err(authFailed);
    if (id == unlinkedId) return const Err(notInAccount);
    // With a preset, the app numbers the account's cameras from 1.
    final n = switch (request.channel) {
      final c? when request.preset != null => c - 1,
      final c => c,
    };
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: account(added: added.values.toSet()),
        ),
      );
    }
    final c = account().channels.where((x) => x.channel == n).firstOrNull;
    if (c == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (added.containsValue(n)) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final cameraId = n == 1 ? doorId : DemoTuya.cameraId;
    added[cameraId] = n;
    return Ok(
      Camera(
        id: cameraId,
        name: request.name?.trim().isNotEmpty ?? false
            ? request.name!.trim()
            : c.name,
        brand: 'tuya',
        model: c.model,
        host: host,
        status: CameraStatus.online,
        capabilities: c.capabilities,
        streams: const [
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
            width: 1920,
            height: 1080,
            fps: 0,
            bitrateKbps: 0,
          ),
        ],
        activity: {for (final d in c.capabilities.detections) d: false},
        cloudVideo: CloudVideo.ask,
      ),
    );
  }

  /// `PUT …/password` for a Tuya camera: the project's new Access Secret.
  /// Null when Tuya takes it.
  AppFailure? signInAgain(String secret) =>
      secret.isEmpty || secret == wrongSecret ? authFailed : null;

  /// The camera is gone: its channel can be added again.
  void remove(String id) => added.remove(id);
}
