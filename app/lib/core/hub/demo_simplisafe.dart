import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's SimpliSafe account (ADR 0068), as the hub's `simplisafe`
/// driver answers: the email first gets SimpliSafe's sign-in page
/// (`maker_consent_needed`); what the browser ends on (any address with a
/// `code`, or a code alone, but not [wrongCode]) lists the account's
/// cameras (`choose_channel`, kind `account`); each is then added with its
/// channel and no code. A sign-in again asks for the page once more.
class DemoSimplisafe {
  /// The cameras and the doorbell, once added.
  static const indoorId = '0192a8f0-0000-7000-8000-00000000dcb1';
  static const outdoorId = '0192a8f0-0000-7000-8000-00000000dcb2';
  static const doorId = '0192a8f0-0000-7000-8000-00000000dcb3';

  /// The demo account (made up) and the host the hub keeps for it.
  static const email = 'owner@example.com';
  static const host = 'simplisafe-5c1e0a7d93b2';

  /// What the browser ends on after the demo's sign-in, and one that's
  /// refused (`maker_code_wrong`).
  static const consentBack =
      'com.simplisafe.mobile://auth.simplisafe.com/ios/com.simplisafe.mobile/callback?code=demo-simplisafe-code&state=demo';
  static const wrongCode = 'wrong';

  /// SimpliSafe's sign-in page for the demo, as the hub names it.
  static const consentUrl =
      'https://auth.simplisafe.com/authorize?client_id=demo&code_challenge_method=S256&response_type=code&state=demo&login_hint=owner%40example.com';

  static const consentNeeded = AppFailure(
    FailureKind.unknown,
    code: MakerConsentNeeded.code,
    status: 409,
    detail: MakerConsentNeeded(url: consentUrl),
  );
  static const codeWrong = AppFailure(
    FailureKind.unknown,
    code: 'maker_code_wrong',
    status: 409,
  );

  /// A SimpliCam or an outdoor camera through SimpliSafe's cloud.
  static CameraCapabilities camera({bool battery = false}) =>
      CameraCapabilities(
        audio: true,
        snapshot: true,
        detections: const [Detection.motion, Detection.person],
        battery: battery,
        cloudVideo: 'simplisafe',
      );

  /// The Video Doorbell Pro.
  static const doorbell = CameraCapabilities(
    audio: true,
    snapshot: true,
    detections: [Detection.motion, Detection.person, Detection.visitor],
    cloudVideo: 'simplisafe',
  );

  /// Signed in (the sign-in kept a while, as the hub does).
  bool signedIn = false;

  /// The channels added so far.
  final added = <int>{};

  static DeviceChannels account({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.account,
    name: 'SimpliSafe',
    channels: [
      DeviceChannel(
        channel: 0,
        name: 'Living Room',
        online: true,
        model: 'SimpliCam, Home',
        added: added.contains(0),
        capabilities: camera(),
      ),
      DeviceChannel(
        channel: 1,
        name: 'Back Yard',
        online: true,
        model: 'Outdoor Camera, Home',
        added: added.contains(1),
        capabilities: camera(battery: true),
      ),
      DeviceChannel(
        channel: 2,
        name: 'Front Door',
        online: true,
        model: 'Video Doorbell Pro, Home',
        added: added.contains(2),
        capabilities: doorbell,
      ),
    ],
  );

  static bool _codeOk(String code) =>
      code.trim() != wrongCode &&
      (code.contains('code=') || !code.contains('://')) &&
      code.trim().length >= 4;

  static String _idOf(int n) => switch (n) {
    0 => indoorId,
    1 => outdoorId,
    _ => doorId,
  };

  /// `POST /v1/cameras` for the brand or preset `simplisafe`.
  Result<Camera> add(AddCameraRequest request) {
    if (request.username.trim().isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    if (request.oauth?.code case final code?) {
      if (!_codeOk(code)) return const Err(codeWrong);
      signedIn = true;
    }
    if (!signedIn) return const Err(consentNeeded);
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
        id: _idOf(n),
        name: request.name?.trim().isNotEmpty ?? false
            ? request.name!.trim()
            : c.name,
        brand: 'simplisafe',
        model: c.model?.split(',').first,
        host: host,
        status: CameraStatus.online,
        capabilities: c.capabilities,
        streams: const [
          StreamInfo(
            id: 'main',
            codec: 'h264',
            width: 1280,
            height: 720,
            fps: 0,
            bitrateKbps: 0,
          ),
          StreamInfo(
            id: 'sub',
            codec: 'h264',
            width: 1280,
            height: 720,
            fps: 0,
            bitrateKbps: 0,
          ),
        ],
        activity: {for (final d in c.capabilities.detections) d: false},
        cloudVideo: CloudVideo.ask,
      ),
    );
  }

  /// `PUT …/password` for a SimpliSafe camera: its sign-in page again.
  /// Null when it's signed in.
  AppFailure? signInAgain(OAuthSignIn? oauth) {
    final code = oauth?.code;
    if (code == null) return consentNeeded;
    if (!_codeOk(code)) return codeWrong;
    signedIn = true;
    return null;
  }
}
