import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's Google Nest account (ADR 0064), as the hub's `nest`
/// driver answers: the add form first gets Google's consent page
/// (`maker_consent_needed`); what the browser ends on (any address with a
/// `code`, or a code alone, but not [wrongCode]) lists the shared devices
/// (`choose_channel`, kind `account`); each is then added with its channel
/// and no code. A sign-in again asks for the consent once more.
class DemoNest {
  /// The doorbell and the camera, once added.
  static const doorId = '0192a8f0-0000-7000-8000-00000000dc91';
  static const cameraId = '0192a8f0-0000-7000-8000-00000000dc92';

  /// The demo's Device Access project (made up).
  static const project = '0f1e2d3c-demo-4000-8000-00000000c0de';
  static const host = 'nest-3a9c51e07b42';

  /// What the browser ends on after the demo's consent, and one that's
  /// refused (`maker_code_wrong`).
  static const consentBack =
      'https://www.google.com/?state=demo&code=4/0Ademo-consent&scope=https://www.googleapis.com/auth/sdm.service';
  static const wrongCode = 'wrong';

  /// Google's consent page for the demo project, as the hub names it.
  static const consentUrl =
      'https://nestservices.google.com/partnerconnections/$project/auth?redirect_uri=https://www.google.com&access_type=offline&prompt=consent&response_type=code&state=demo';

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

  /// A doorbell through Google's WebRTC: no talk-back, no live picture.
  static const doorbell = CameraCapabilities(
    audio: true,
    detections: [Detection.motion, Detection.person, Detection.visitor],
    cloudVideo: 'nest',
  );

  /// An older camera through Google's RTSPS.
  static const camera = CameraCapabilities(
    audio: true,
    detections: [Detection.motion, Detection.person],
    cloudVideo: 'nest',
  );

  /// Signed in (the consent's tokens kept a while, as the hub does).
  bool signedIn = false;

  /// The channels added so far.
  final added = <int>{};

  static DeviceChannels account({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.account,
    name: 'Google Nest',
    channels: [
      DeviceChannel(
        channel: 0,
        name: 'Garage',
        online: true,
        model: 'Nest Cam',
        added: added.contains(0),
        capabilities: camera,
      ),
      DeviceChannel(
        channel: 1,
        name: 'Front Door',
        online: true,
        model: 'Nest Doorbell',
        added: added.contains(1),
        capabilities: doorbell,
      ),
    ],
  );

  static bool _codeOk(String code) =>
      code.trim() != wrongCode &&
      (code.contains('code=') || !code.contains('://')) &&
      code.trim().length >= 4;

  /// `POST /v1/cameras` for the brand or preset `nest`.
  Result<Camera> add(AddCameraRequest request) {
    final oauth = request.oauth;
    if (request.username.trim().isEmpty ||
        request.password.isEmpty ||
        (oauth?.clientId ?? '').isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    if (request.password == 'wrong') {
      return const Err(
        AppFailure(FailureKind.cameraAuthFailed, code: 'camera_auth_failed'),
      );
    }
    if (oauth!.code case final code?) {
      if (!_codeOk(code)) return const Err(codeWrong);
      signedIn = true;
    }
    if (!signedIn) return const Err(consentNeeded);
    // With a preset, the app numbers the account's devices from 1.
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
        id: n == 1 ? doorId : cameraId,
        name: request.name?.trim().isNotEmpty ?? false
            ? request.name!.trim()
            : c.name,
        brand: 'nest',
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

  /// `PUT …/password` for a Nest camera: Google's consent again. Null when
  /// it's signed in.
  AppFailure? signInAgain(OAuthSignIn? oauth) {
    final code = oauth?.code;
    if (code == null) return consentNeeded;
    if (!_codeOk(code)) return codeWrong;
    signedIn = true;
    return null;
  }
}
