import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';

/// The demo hub's servers that hold cameras (bridges, ADR 0074: Home
/// Assistant, Synology Surveillance Station, Frigate, Blue Iris) and the
/// LAN protocols of ADR 0079 to 0081 (a TP-Link Kasa camera, a DoorBird,
/// an ESeeCloud recorder), as their drivers answer: a server or recorder
/// lists its cameras (`choose_channel`) and each is added with its
/// channel; a Kasa camera and a DoorBird are added at once. The password
/// `wrong` is refused before this (the demo's rule for every login).
class DemoBridges {
  /// The first camera added here; the next ones count up.
  static const firstId = 0xdd51;

  /// Which source a request is for: its brand, or its preset's driver.
  static String? sourceOf(AddCameraRequest r) => switch (r.brand ?? r.preset) {
    'homeassistant' || 'home-assistant' => 'homeassistant',
    'synology' || 'synology-surveillance' => 'synology',
    'frigate' => 'frigate',
    'blueiris' || 'blue-iris' => 'blueiris',
    'bubble' || 'eseecloud' => 'bubble',
    'kasa' => 'kasa',
    'doorbird' => 'doorbird',
    _ => null,
  };

  static const _watched = CameraCapabilities(
    snapshot: true,
    audio: true,
    detections: [
      Detection.motion,
      Detection.person,
      Detection.vehicle,
      Detection.pet,
    ],
  );

  static const _doorbell = CameraCapabilities(
    snapshot: true,
    audio: true,
    talk: true,
    detections: [Detection.motion, Detection.person, Detection.visitor],
  );

  /// A DoorBird: presses ring, motion, talk; never the door.
  static const doorbird = CameraCapabilities(
    snapshot: true,
    audio: true,
    talk: true,
    detections: [Detection.visitor, Detection.motion],
  );

  /// A Kasa camera: video and sound only (its events are TP-Link's).
  static const kasa = CameraCapabilities(audio: true);

  static DeviceChannel _channel(
    int n,
    String name,
    CameraCapabilities caps,
    Set<int> added, {
    String? model,
  }) => DeviceChannel(
    channel: n,
    name: name,
    online: true,
    model: model,
    added: added.contains(n),
    capabilities: caps,
  );

  /// A server's or recorder's cameras; null for a single camera.
  static DeviceChannels? listing(String source, {Set<int> added = const {}}) =>
      switch (source) {
        'homeassistant' => DeviceChannels(
          kind: DeviceKind.hub,
          name: 'Home Assistant',
          channels: [
            _channel(0, 'Front door', _doorbell, added),
            _channel(1, 'Garden', _watched, added),
          ],
        ),
        'synology' => DeviceChannels(
          kind: DeviceKind.nvr,
          name: 'Surveillance Station',
          model: 'DS923+',
          channels: [
            _channel(
              0,
              'Driveway',
              const CameraCapabilities(
                snapshot: true,
                audio: true,
                detections: [Detection.motion],
              ),
              added,
            ),
            _channel(
              1,
              'Backyard',
              const CameraCapabilities(
                snapshot: true,
                detections: [Detection.motion],
              ),
              added,
            ),
          ],
        ),
        'frigate' => DeviceChannels(
          kind: DeviceKind.nvr,
          name: 'Frigate',
          channels: [
            _channel(0, 'Front yard', _watched, added),
            _channel(1, 'Side gate', _watched, added),
          ],
        ),
        'blueiris' => DeviceChannels(
          kind: DeviceKind.nvr,
          name: 'Blue Iris',
          channels: [
            _channel(0, 'Front door', _watched, added),
            _channel(1, 'Driveway', _watched, added),
          ],
        ),
        'bubble' => DeviceChannels(
          kind: DeviceKind.nvr,
          name: 'Recorder',
          channels: [
            for (var i = 0; i < 4; i++)
              _channel(
                i,
                'Channel ${i + 1}',
                const CameraCapabilities(audio: true),
                added,
              ),
          ],
        ),
        _ => null,
      };

  /// The channels added so far: camera id → (source, channel).
  final added = <String, (String, int)>{};

  /// Single cameras added: camera id → (source, host).
  final _singles = <String, (String, String)>{};
  var _n = 0;

  Set<int> _addedOf(String source) => {
    for (final v in added.values)
      if (v.$1 == source) v.$2,
  };

  String _nextId() =>
      '0192a8f0-0000-7000-8000-${(firstId + _n++).toRadixString(16).padLeft(12, '0')}';

  static const _streams = [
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

  /// `POST /v1/cameras` for one of these sources; null for any other.
  Result<Camera>? add(AddCameraRequest request) {
    final source = sourceOf(request);
    if (source == null) return null;
    final name = request.name?.trim();
    final list = listing(source, added: _addedOf(source));
    if (list == null) return _single(source, request, name);
    final n = request.channel;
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
    if (c == null) {
      return const Err(
        AppFailure(FailureKind.unsupported, code: 'unsupported'),
      );
    }
    if (c.added) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final id = _nextId();
    added[id] = (source, n);
    return Ok(
      Camera(
        id: id,
        name: name != null && name.isNotEmpty ? name : c.name,
        brand: source,
        model: list.model ?? list.name,
        host: request.host,
        status: CameraStatus.online,
        capabilities: c.capabilities,
        streams: _streams,
        activity: {for (final d in c.capabilities.detections) d: false},
      ),
    );
  }

  Result<Camera> _single(String source, AddCameraRequest r, String? name) {
    if (_singles.values.any((v) => v == (source, r.host))) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final door = source == 'doorbird';
    final caps = door ? doorbird : kasa;
    final id = _nextId();
    _singles[id] = (source, r.host);
    return Ok(
      Camera(
        id: id,
        name: name != null && name.isNotEmpty
            ? name
            : door
            ? 'Front door'
            : 'Nursery',
        brand: source,
        model: door ? 'DoorBird D1101V' : 'KC120(US)',
        host: r.host,
        status: CameraStatus.online,
        capabilities: caps,
        streams: _streams,
        activity: {for (final d in caps.detections) d: false},
      ),
    );
  }

  /// The camera is gone: its channel can be added again.
  void remove(String id) {
    added.remove(id);
    _singles.remove(id);
  }
}
