import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's go2rtc sources (ADR 0091 to 0094), as their drivers
/// answer: a GoPro and a Creality K2 printer added with no login; a
/// Flussonic server's streams (`choose_channel`, kind `nvr`, the disabled
/// one refused); a Roborock account with the owner's opt-in
/// (`maker_cloud_off` without it), its emailed code (any six digits but
/// `000000`), its vacuums (`choose_channel`, kind `account`), the one
/// without a camera refused and the pattern `9876` refused. Ids from
/// `…de51` in the order added.
class DemoMoreSources {
  static const firstId = 0xde51;

  /// Which source a request is for: its brand, or its preset.
  static String? sourceOf(AddCameraRequest r) => switch (r.brand ?? r.preset) {
    'gopro' => 'gopro',
    'creality' => 'creality',
    'flussonic' => 'flussonic',
    'roborock' => 'roborock',
    _ => null,
  };

  /// The Roborock account's host on the hub (`roborock-` and 12 hex digits
  /// of its email's SHA-256).
  static const roborockHost = 'roborock-c8cd3c642730';

  static const codeNeeded = AppFailure(
    FailureKind.unknown,
    code: MakerCodeNeeded.code,
    status: 409,
    detail: MakerCodeNeeded(sentTo: 'o***@example.com'),
  );

  static bool codeOk(String code) =>
      RegExp(r'^\d{6}$').hasMatch(code.trim()) && code.trim() != '000000';

  static const _video = CameraCapabilities();
  static const _stream = CameraCapabilities(
    snapshot: true,
    audio: true,
    detections: [Detection.motion, Detection.person, Detection.vehicle],
  );
  static const _vacuum = CameraCapabilities(audio: true);

  static DeviceChannel _channel(
    int n,
    String name,
    CameraCapabilities caps,
    Set<int> added, {
    String? model,
    bool online = true,
  }) => DeviceChannel(
    channel: n,
    name: name,
    online: online,
    model: model,
    added: added.contains(n),
    capabilities: caps,
  );

  static DeviceChannels flussonic({Set<int> added = const {}}) =>
      DeviceChannels(
        kind: DeviceKind.nvr,
        name: 'Flussonic',
        model: 'Flussonic Media Server',
        channels: [
          _channel(0, 'Front door', _stream, added),
          _channel(1, 'Garage', _stream, added),
          _channel(2, 'Back yard', _stream, added, online: false),
        ],
      );

  static DeviceChannels roborock({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.account,
    name: 'Roborock',
    channels: [
      _channel(0, 'Downstairs', _vacuum, added, model: 'Roborock S7 MaxV'),
      _channel(1, 'Kitchen', _vacuum, added, model: 'Roborock Q7+'),
      _channel(2, 'Upstairs', _vacuum, added, model: 'Roborock S8 MaxV Ultra'),
    ],
  );

  /// Cameras added here: id → (source, channel or -1, host).
  final added = <String, (String, int, String)>{};
  var _n = 0;
  String? _roborockSignedIn;

  String _nextId() =>
      '0192a8f0-0000-7000-8000-${(firstId + _n++).toRadixString(16).padLeft(12, '0')}';

  Set<int> _addedOf(String source) => {
    for (final v in added.values)
      if (v.$1 == source && v.$2 >= 0) v.$2,
  };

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
      width: 1920,
      height: 1080,
      fps: 0,
      bitrateKbps: 0,
    ),
  ];

  static const _alreadyAdded = AppFailure(
    FailureKind.unknown,
    code: 'already_added',
    status: 409,
  );
  static const _unsupported = AppFailure(
    FailureKind.unsupported,
    code: 'unsupported',
  );

  Camera _camera(
    String source,
    int channel,
    String host,
    String name,
    String model,
    CameraCapabilities caps,
    AddCameraRequest r,
  ) {
    final id = _nextId();
    added[id] = (source, channel, host);
    final typed = r.name?.trim();
    return Camera(
      id: id,
      name: typed != null && typed.isNotEmpty ? typed : name,
      brand: source,
      model: model,
      host: host,
      status: CameraStatus.online,
      capabilities: caps,
      streams: _h264,
      activity: {for (final d in caps.detections) d: false},
    );
  }

  /// `POST /v1/cameras` for one of these sources; null for any other.
  Result<Camera>? add(AddCameraRequest r) {
    final source = sourceOf(r);
    if (source == null) return null;
    switch (source) {
      case 'gopro' || 'creality':
        if (added.values.any((v) => v.$1 == source && v.$3 == r.host)) {
          return const Err(_alreadyAdded);
        }
        final gopro = source == 'gopro';
        return Ok(
          _camera(
            source,
            -1,
            r.host,
            gopro ? 'HERO12 Black' : 'Printer',
            gopro ? 'HERO12 Black' : 'Creality K2',
            _video,
            r,
          ),
        );
      case 'flussonic':
        if (r.password.isEmpty || r.password == 'wrong') {
          return const Err(
            AppFailure(
              FailureKind.cameraAuthFailed,
              code: 'camera_auth_failed',
            ),
          );
        }
        final list = flussonic(added: _addedOf(source));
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
        if (c == null) return const Err(_unsupported);
        if (c.added) return const Err(_alreadyAdded);
        return Ok(
          _camera(source, n, r.host, c.name, 'Flussonic', c.capabilities, r),
        );
      default:
        return _roborock(r);
    }
  }

  Result<Camera> _roborock(AddCameraRequest r) {
    if (!r.makerCloud) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'maker_cloud_off', status: 409),
      );
    }
    final email = r.username.trim().toLowerCase();
    if (email.isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    if (_roborockSignedIn != email) {
      final code = r.makerCode;
      if (code == null) return const Err(codeNeeded);
      if (!codeOk(code)) {
        return const Err(
          AppFailure(
            FailureKind.unknown,
            code: 'maker_code_wrong',
            status: 409,
          ),
        );
      }
      _roborockSignedIn = email;
    }
    // With a preset, the app numbers the account's vacuums from 1.
    final n = switch (r.channel) {
      final c? when r.preset != null => c - 1,
      final c => c,
    };
    final list = roborock(added: _addedOf('roborock'));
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
    // The Q7+ has no camera.
    if (c == null || n == 1) return const Err(_unsupported);
    if (c.added) return const Err(_alreadyAdded);
    if (r.password.trim() == '9876') {
      return const Err(
        AppFailure(FailureKind.cameraAuthFailed, code: 'camera_auth_failed'),
      );
    }
    return Ok(
      _camera(
        'roborock',
        n,
        roborockHost,
        c.name,
        c.model ?? 'Roborock',
        c.capabilities,
        r,
      ),
    );
  }

  /// A Roborock camera signs in again (`PUT /v1/cameras/{id}/password`):
  /// its pattern (`9876` refused; none is fine), then Roborock's code,
  /// unless another of the account's cameras just signed in (the hub
  /// keeps a sign-in 15 minutes).
  AppFailure? roborockSignInAgain(String pattern, String? code) {
    if (pattern.trim() == '9876') {
      return const AppFailure(
        FailureKind.cameraAuthFailed,
        code: 'camera_auth_failed',
      );
    }
    if (_roborockAgain) return null;
    if (code == null) return codeNeeded;
    if (!codeOk(code)) {
      return const AppFailure(
        FailureKind.unknown,
        code: 'maker_code_wrong',
        status: 409,
      );
    }
    _roborockAgain = true;
    return null;
  }

  var _roborockAgain = false;

  /// Roborock revoked the sign-in: the next one needs the code again.
  void revokeRoborock() {
    _roborockSignedIn = null;
    _roborockAgain = false;
  }

  /// The camera is gone: it can be added again.
  void remove(String id) => added.remove(id);
}
