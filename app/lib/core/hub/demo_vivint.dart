import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's Vivint account (ADR 0072), as the hub's `vivint` driver
/// answers: nothing without the owner's opt-in (`maker_cloud_off`), the
/// email and password, then Vivint's code (any six digits but `000000`),
/// then the account's cameras (`choose_channel`, kind `account`), each
/// added with its channel and no code. Their video is on the home
/// network: no cloud video, no first-view question.
class DemoVivint {
  /// The cameras, once added.
  static const doorId = '0192a8f0-0000-7000-8000-00000000dcf1';
  static const yardId = '0192a8f0-0000-7000-8000-00000000dcf2';
  static const garageId = '0192a8f0-0000-7000-8000-00000000dcf3';

  /// The account's host on the hub (`vivint-` and 12 hex digits of its
  /// email's SHA-256), the same for each camera.
  static const host = 'vivint-c8cd3c642730';

  /// What Vivint says while signing in.
  static const off = AppFailure(
    FailureKind.unknown,
    code: 'maker_cloud_off',
    status: 409,
  );
  static const codeNeeded = AppFailure(
    FailureKind.unknown,
    code: MakerCodeNeeded.code,
    status: 409,
    detail: MakerCodeNeeded(sentTo: 'your phone or email'),
  );
  static const codeWrong = AppFailure(
    FailureKind.unknown,
    code: 'maker_code_wrong',
    status: 409,
  );

  static bool codeOk(String code) =>
      RegExp(r'^\d{6}$').hasMatch(code.trim()) && code.trim() != '000000';

  /// A doorbell with a stream of its own, and two cameras through the
  /// panel: video on the LAN, events from Vivint's cloud.
  static const doorbell = CameraCapabilities(
    audio: true,
    snapshot: true,
    detections: [Detection.motion, Detection.person, Detection.visitor],
  );
  static const camera = CameraCapabilities(
    audio: true,
    snapshot: true,
    detections: [Detection.motion, Detection.person],
  );

  /// The email that signed in, kept 15 minutes as the hub does.
  String? _signedIn;

  /// The channels added so far, by camera id.
  final added = <String, int>{};

  static DeviceChannels account({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.account,
    name: 'Vivint',
    channels: [
      DeviceChannel(
        channel: 0,
        name: 'Front Door',
        online: true,
        model: 'Doorbell Camera Pro Gen 2, Home',
        added: added.contains(0),
        capabilities: doorbell,
      ),
      DeviceChannel(
        channel: 1,
        name: 'Backyard',
        online: true,
        model: 'Outdoor Camera Pro Gen 2, Home',
        added: added.contains(1),
        capabilities: camera,
      ),
      DeviceChannel(
        channel: 2,
        name: 'Garage',
        online: true,
        model: 'Outdoor Camera Pro, Cabin',
        added: added.contains(2),
        capabilities: camera,
      ),
    ],
  );

  /// `POST /v1/cameras` for the brand `vivint` or the preset `vivint`.
  Result<Camera> add(AddCameraRequest request) {
    if (!request.makerCloud) return const Err(off);
    final email = request.username.trim().toLowerCase();
    if (email.isEmpty || request.password.isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    if (_signedIn != email) {
      final code = request.makerCode;
      if (code == null) return const Err(codeNeeded);
      if (!codeOk(code)) return const Err(codeWrong);
      _signedIn = email;
    }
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
    final id = switch (n) {
      0 => doorId,
      1 => yardId,
      _ => garageId,
    };
    added[id] = n;
    return Ok(
      Camera(
        id: id,
        name: request.name?.trim().isNotEmpty ?? false
            ? request.name!.trim()
            : c.name,
        brand: 'vivint',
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
            fps: 15,
            bitrateKbps: 0,
          ),
          StreamInfo(
            id: 'sub',
            codec: 'h264',
            width: 640,
            height: 360,
            fps: 15,
            bitrateKbps: 0,
          ),
        ],
        activity: {for (final d in c.capabilities.detections) d: false},
      ),
    );
  }

  /// `PUT …/password` for a Vivint camera: the password, then Vivint's
  /// code. Null when Vivint takes them.
  AppFailure? signInAgain(String password, String? code) {
    if (password.isEmpty || password == 'wrong') {
      return const AppFailure(
        FailureKind.cameraAuthFailed,
        code: 'camera_auth_failed',
      );
    }
    if (code == null) return codeNeeded;
    if (!codeOk(code)) return codeWrong;
    return null;
  }

  /// Vivint revoked the sign-in: the next one needs the code again.
  void revoke() => _signedIn = null;

  /// The camera is gone: its channel can be added again.
  void remove(String id) => added.remove(id);
}
