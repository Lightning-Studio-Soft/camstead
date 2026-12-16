import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's Verkada organization (ADR 0073), as the hub's `verkada`
/// driver answers: the organization's id and an API key list its cameras
/// (`choose_channel`, kind `account`), each then added with its channel.
/// Never a code; video through Verkada's cloud, asked at the first live
/// view. The key [wrongKey] is refused (`camera_auth_failed`); the
/// organization [emptyOrg] has no cameras the key reaches
/// (`not_in_account`).
class DemoVerkada {
  /// The lobby, the loading dock and the front desk, once added.
  static const lobbyId = '0192a8f0-0000-7000-8000-00000000dd01';
  static const dockId = '0192a8f0-0000-7000-8000-00000000dd02';
  static const deskId = '0192a8f0-0000-7000-8000-00000000dd03';

  /// The organization's host on the hub (`verkada-` and 12 hex digits of
  /// its id's SHA-256), the same for every camera of the organization.
  static const host = 'verkada-3802b6555f74';

  /// The demo's made-up organization, the one whose key reaches no
  /// camera, and the key Verkada refuses.
  static const orgId = '1f2e3d4c-0000-4000-8000-00000000fa4e';
  static const emptyOrg = 'empty';
  static const wrongKey = 'wrong';

  static const authFailed = AppFailure(
    FailureKind.cameraAuthFailed,
    code: 'camera_auth_failed',
  );
  static const notInAccount = AppFailure(
    FailureKind.unknown,
    code: 'not_in_account',
    status: 409,
  );

  /// A Verkada camera: video only through Verkada's cloud.
  static const camera = CameraCapabilities(
    audio: true,
    detections: [Detection.motion, Detection.person, Detection.vehicle],
    cloudVideo: 'verkada',
  );

  /// The channels added so far, by camera id.
  final added = <String, int>{};

  static const List<String> _ids = [lobbyId, dockId, deskId];

  static DeviceChannels account({Set<int> added = const {}}) => DeviceChannels(
    kind: DeviceKind.account,
    name: 'Verkada',
    channels: [
      for (final (n, name, model) in const [
        (0, 'Lobby', 'Verkada CD52, HQ'),
        (1, 'Loading Dock', 'Verkada CB52-E, HQ'),
        (2, 'Front Desk', 'Verkada CD42, Annex'),
      ])
        DeviceChannel(
          channel: n,
          name: name,
          online: true,
          model: model,
          added: added.contains(n),
          capabilities: camera,
        ),
    ],
  );

  /// `POST /v1/cameras` for the brand or the preset `verkada`.
  Result<Camera> add(AddCameraRequest request) {
    final org = request.username.trim();
    if (org.isEmpty || request.password.trim().isEmpty) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'invalid_request'),
      );
    }
    if (request.password.trim() == wrongKey) return const Err(authFailed);
    if (org == emptyOrg) return const Err(notInAccount);
    // With a preset, the app numbers the organization's cameras from 1.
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
    final id = _ids[n];
    added[id] = n;
    return Ok(
      Camera(
        id: id,
        name: request.name?.trim().isNotEmpty ?? false
            ? request.name!.trim()
            : c.name,
        brand: 'verkada',
        model: c.model!.split(',').first,
        host: host,
        status: CameraStatus.online,
        capabilities: c.capabilities,
        streams: [
          for (final s in const ['main', 'sub'])
            StreamInfo(
              id: s,
              codec: 'h264',
              width: 0,
              height: 0,
              fps: 0,
              bitrateKbps: 0,
            ),
        ],
        activity: {for (final d in c.capabilities.detections) d: false},
        cloudVideo: CloudVideo.ask,
      ),
    );
  }

  /// `PUT …/password` for a Verkada camera: the organization's new API
  /// key. Null when Verkada takes it.
  AppFailure? signInAgain(String key) =>
      key.trim().isEmpty || key.trim() == wrongKey ? authFailed : null;

  /// The camera is gone: its channel can be added again.
  void remove(String id) => added.remove(id);
}
