import 'dart:async';
import 'dart:convert';
import 'dart:io';

/// Where the runner (tool/journeys.sh) put things for this journey's process.
abstract final class Run {
  static final Map<String, String> _env = Platform.environment;
  static String _need(String key) =>
      _env[key] ?? (throw StateError('$key is missing: run make journeys'));

  /// Which journey this process runs.
  static String get journey => _env['JOURNEY'] ?? '';

  /// Its own folder, emptied before it started.
  static String get dir => _need('JOURNEY_DIR');
  static String get cloud => _need('JOURNEY_CLOUD');
  static String get hubBinary => _need('JOURNEY_HUB');
  static String get cameraBinary => _need('JOURNEY_CAMERA');

  /// The test pattern's RTSP server (`/main`, `/sub`).
  static String get rtsp => _need('JOURNEY_RTSP');
}

/// A port free a moment ago.
Future<int> freePort() async {
  final s = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
  final port = s.port;
  await s.close();
  return port;
}

Future<int> _freeUdpPort() async {
  final s = await RawDatagramSocket.bind(InternetAddress.loopbackIPv4, 0);
  final port = s.port;
  s.close();
  return port;
}

/// Remembered, so the runner can stop it if the app dies first.
void _started(Process p) =>
    File('${Run.dir}/pids')
        .writeAsStringSync('${p.pid}\n', mode: FileMode.append, flush: true);

/// Real HTTP, outside the app: what another phone, or a person at the hub,
/// does. The test hub's certificate is self-signed.
class Http {
  Http(this.base);
  final String base;
  static final _client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 10)
    ..badCertificateCallback = (_, _, _) => true;

  Future<({int status, Object? json, String body})> send(
    String method,
    String path, {
    Object? body,
    String? token,
  }) async {
    final req = await _client.openUrl(method, Uri.parse('$base$path'));
    if (token != null) req.headers.set('authorization', 'Bearer $token');
    if (body != null) {
      req.headers.contentType = ContentType.json;
      req.write(jsonEncode(body));
    }
    final res = await req.close();
    final text = await utf8.decodeStream(res);
    Object? json;
    try {
      json = text.isEmpty ? null : jsonDecode(text);
    } on FormatException {
      json = null;
    }
    return (status: res.statusCode, json: json, body: text);
  }

  /// [send], which must answer 2xx.
  Future<Map<String, dynamic>> ok(
    String method,
    String path, {
    Object? body,
    String? token,
  }) async {
    final r = await send(method, path, body: body, token: token);
    if (r.status < 200 || r.status > 299) {
      throw StateError('$method $path: HTTP ${r.status} ${r.body}');
    }
    final json = r.json;
    return json is Map<String, dynamic> ? json : {'items': json};
  }
}

/// The outside of one journey: a hub process of its own, a camera of its
/// own, and the shared local cloud (each journey has its own accounts there).
class World {
  final List<Process> _processes = [];
  late final Http cloud = Http(Run.cloud);

  TestHub? _hub;
  TestHub get hub => _hub!;

  /// A new hub with nobody in it. Its "Camstead cloud" is the local one;
  /// whether it's used stays the owner's choice in the app.
  Future<TestHub> startHub({String name = 'hub'}) async {
    final h = TestHub(
      dir: '${Run.dir}/$name',
      port: await freePort(),
      udp: await _freeUdpPort(),
    );
    await h.start();
    _hub ??= h;
    _hubs.add(h);
    return h;
  }

  final List<TestHub> _hubs = [];

  /// A camera on the network: the fake ONVIF one in front of the test
  /// pattern. It sees a vehicle every [eventsEvery] seconds. Its address.
  /// Its serial is its own unless [serial] says ("0" is what cheap
  /// cameras answer).
  Future<String> startCamera({int eventsEvery = 8, String? serial}) async {
    final p = await Process.start(
      Run.cameraBinary,
      ['127.0.0.1:0', '--rtsp', Run.rtsp, '--events', '$eventsEvery'],
      environment: {
        'FAKE_ONVIF_SERIAL':
            serial ?? 'J${DateTime.now().microsecondsSinceEpoch}',
      },
    );
    _processes.add(p);
    _started(p);
    final log = File('${Run.dir}/camera-${p.pid}.log').openWrite();
    final address = Completer<String>();
    p.stdout.transform(utf8.decoder).transform(const LineSplitter()).listen((
      line,
    ) {
      log.writeln(line);
      if (line.startsWith('listening ') && !address.isCompleted) {
        address.complete(line.substring('listening '.length));
      }
    });
    p.stderr.transform(utf8.decoder).listen(log.write);
    return await address.future.timeout(const Duration(seconds: 10));
  }

  static const cameraUser = 'camstead';
  static const cameraPassword = 'fake-camera-pw';

  /// An address the local cloud signs in with its fixed code.
  String email([String who = 'owner']) =>
      '$who-${Run.journey}-${DateTime.now().microsecondsSinceEpoch}'
      '@e2e.camstead.test';
  static const code = '424242';

  /// Signs in outside the app (another phone): the account's token and id.
  Future<({String token, String id})> signIn(String email) async {
    await cloud.ok('POST', '/v1/auth/email/start', body: {'email': email});
    final r = await cloud.ok(
      'POST',
      '/v1/auth/email/verify',
      body: {'email': email, 'code': code},
    );
    return (
      token: r['accessToken'] as String,
      id: (r['user'] as Map)['id'] as String,
    );
  }

  /// What the cloud says [token]'s account has.
  Future<Map<String, dynamic>> entitlements(String token) =>
      cloud.ok('GET', '/v1/me/entitlements', token: token);

  Future<void> stop() async {
    for (final h in _hubs) {
      await h.stop();
    }
    for (final p in _processes) {
      p.kill();
    }
  }
}

/// A `camstead-hub` process in a folder of its own.
class TestHub {
  TestHub({required this.dir, required this.port, required this.udp});
  final String dir;
  final int port;
  final int udp;
  Process? _process;

  late final Http api = Http('https://127.0.0.1:$port');

  List<String> get _args => [
    '--data-dir',
    dir,
    '--port',
    '$port',
    '--udp-port',
    '$udp',
    '--hosted-cloud-url',
    Run.cloud,
  ];

  Future<void> start() async {
    Directory(dir).createSync(recursive: true);
    final log = File('$dir.log').openWrite(mode: FileMode.append);
    final p = await Process.start(
      Run.hubBinary,
      [..._args, 'run'],
      environment: {'RUST_LOG': 'info,str0m=warn'},
    );
    _process = p;
    _started(p);
    p.stdout.transform(utf8.decoder).listen(log.write);
    p.stderr.transform(utf8.decoder).listen(log.write);
    final end = DateTime.now().add(const Duration(seconds: 40));
    while (DateTime.now().isBefore(end)) {
      try {
        final r = await api.send('GET', '/v1/hub');
        if (r.status == 200) return;
      } on Object {
        // Not listening yet.
      }
      await Future<void>.delayed(const Duration(milliseconds: 200));
    }
    throw StateError('the hub did not start: $dir.log');
  }

  /// Pulls its plug ([start] again brings it back).
  Future<void> stop() async {
    final p = _process;
    _process = null;
    if (p == null) return;
    p.kill();
    await p.exitCode.timeout(
      const Duration(seconds: 10),
      onTimeout: () {
        p.kill(ProcessSignal.sigkill);
        return -1;
      },
    );
  }

  Future<String> get id async =>
      (await api.ok('GET', '/v1/hub'))['id'] as String;

  /// `camstead-hub pair`: the link its QR code holds.
  Future<String> pairLink() async {
    final r = await Process.run(Run.hubBinary, [..._args, 'pair']);
    final link = RegExp(r'camstead://pair\?\S+').stringMatch('${r.stdout}');
    if (link == null) throw StateError('no pairing link: ${r.stderr}');
    return link;
  }

  /// Another phone, paired first, so it's the owner. Its token.
  Future<String> pairOwner({String name = 'Owner phone'}) async {
    final code = Uri.parse(await pairLink()).queryParameters['c'];
    final r = await api.ok(
      'POST',
      '/v1/pair',
      body: {'code': code, 'deviceName': name, 'platform': 'android'},
    );
    return r['token'] as String;
  }

  /// Adds the fake camera at [address] as [token]'s phone. Its id.
  Future<String> addCamera(
    String token,
    String address, {
    String name = 'Porch',
  }) async {
    final r = await api.ok(
      'POST',
      '/v1/cameras',
      token: token,
      body: {
        'brand': 'onvif',
        'host': address,
        'username': World.cameraUser,
        'password': World.cameraPassword,
        'name': name,
      },
    );
    return (r['camera'] as Map<String, dynamic>? ?? r)['id'] as String;
  }
}
