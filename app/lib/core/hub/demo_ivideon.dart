import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's Ivideon account (ADR 0101), as the hub's `ivideon`
/// driver answers: the account's email and password (any but [wrong]) list
/// its servers' cameras (`choose_channel`, kind `account`), no code; each
/// is then added with its channel. A sign-in again takes the password.
class DemoIvideon {
  /// The cameras, once added.
  static const shopId = '0192a8f0-0000-7000-8000-00000000def4';
  static const backId = '0192a8f0-0000-7000-8000-00000000def5';

  /// The demo account (made up), the password it refuses, and the host
  /// the hub keeps for it.
  static const email = 'owner@example.com';
  static const wrong = 'wrong';
  static const host = 'ivideon-c8cd3c642730';

  static const authFailed = AppFailure(
    FailureKind.cameraAuthFailed,
    code: 'camera_auth_failed',
  );

  /// A camera with its microphone, and one without.
  static const withSound = CameraCapabilities(
    audio: true,
    snapshot: true,
    cloudVideo: 'ivideon',
  );
  static const quiet = CameraCapabilities(
    snapshot: true,
    cloudVideo: 'ivideon',
  );

  /// Signed in (the sign-in kept a while, as the hub does).
  bool signedIn = false;

  /// The channels added so far.
  final added = <int>{};

  static DeviceChannels account({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.account,
    name: 'Ivideon',
    channels: [
      DeviceChannel(
        channel: 0,
        name: 'Shop floor',
        online: true,
        model: 'Ivideon camera, Shop',
        added: added.contains(0),
        capabilities: withSound,
      ),
      DeviceChannel(
        channel: 1,
        name: 'Back room',
        online: true,
        model: 'Ivideon camera, Shop',
        added: added.contains(1),
        capabilities: quiet,
      ),
    ],
  );

  /// `POST /v1/cameras` for the brand or preset `ivideon`.
  Result<Camera> add(AddCameraRequest request) {
    if (request.username.trim().isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    if (!signedIn) {
      if (request.password.isEmpty || request.password == wrong) {
        return const Err(authFailed);
      }
      signedIn = true;
    }
    final n = request.channel;
    if (n == null) {
      return Err(
        AppFailure(
          FailureKind.unknown,
          code: 'choose_channel',
          status: 409,
          detail: account(added: added),
        ),
      );
    }
    final c = account().channels.where((x) => x.channel == n).firstOrNull;
    if (c == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (added.contains(n)) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    added.add(n);
    return Ok(
      Camera(
        id: n == 0 ? shopId : backId,
        name: request.name?.trim().isNotEmpty ?? false
            ? request.name!.trim()
            : c.name,
        brand: 'ivideon',
        model: c.model?.split(',').first,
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
        cloudVideo: CloudVideo.ask,
      ),
    );
  }

  /// `PUT …/password` for an Ivideon camera: null once signed in.
  AppFailure? signInAgain(String password) {
    if (password.isEmpty || password == wrong) return authFailed;
    signedIn = true;
    return null;
  }
}
