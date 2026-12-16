import 'dart:async';
import 'dart:io';
import 'dart:isolate';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_library.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead_hub_native/camstead_hub_native.dart';
import 'package:equatable/equatable.dart';
import 'package:path_provider/path_provider.dart';

/// The hub running inside the app, as [PhoneHub.start] reports it.
class PhoneHubInfo extends Equatable {
  const PhoneHubInfo({
    required this.hubId,
    required this.address,
    required this.fingerprint,
    required this.devices,
    this.home = false,
    this.lan = const [],
    this.sealed = false,
  });

  factory PhoneHubInfo.fromJson(Map<String, dynamic> j) => PhoneHubInfo(
    hubId: j['hubId'] as String,
    address: j['address'] as String,
    fingerprint: j['fingerprint'] as String,
    devices: (j['devices'] as num).toInt(),
    home: j['home'] == true,
    lan: [for (final a in (j['lan'] as List?) ?? const []) a as String],
    sealed: j['sealed'] == true,
  );

  final String hubId;

  /// `127.0.0.1:<port>`: how this app reaches it.
  final String address;
  final String fingerprint;

  /// Devices paired with it (this app, once set up).
  final int devices;

  /// It's the hub of the home ([PhoneHub.setHome]).
  final bool home;

  /// Where other phones at home reach it (`host:port`), when [home].
  final List<String> lan;

  /// Its secrets are sealed with the phone's key (ADR 0044).
  final bool sealed;

  @override
  List<Object?> get props => [
    hubId,
    address,
    fingerprint,
    devices,
    home,
    lan,
    sealed,
  ];
}

/// "Just this phone" (ADR 0012, ADR 0018): the real hub, built into the app,
/// talks to the cameras on the home network. The app pairs with it like
/// any hub, so every screen works the same. It runs while the app does,
/// unless it's the hub of the home ([home]).
abstract interface class PhoneHub {
  /// This device can run the hub: the build carries it (phones, and
  /// computers since ADR 0109; not host tests) and its library loads here.
  bool get available;

  /// A phone build whose hub library doesn't load on this phone (none for
  /// its ABI, or a broken one): Phone only and Use as hub say so in one
  /// line instead of failing at the first call. Also a Linux computer
  /// with no keyring for its key ([needsKeyring]).
  bool get unsupported;

  /// Linux without a Secret Service: the hub can't keep its key, so Use
  /// this computer says that instead (ADR 0109).
  bool get needsKeyring;

  /// The phone hub's id once this phone was set up with it.
  String? get hubId;

  /// This phone can be the hub of the home (Android: a service keeps it
  /// running).
  bool get canBeHome;

  /// It's the hub of the home: an old phone kept at home. Other phones pair
  /// with it on the home network or from away, it sends alerts, and it keeps
  /// running with the app closed and after a reboot.
  bool get home;

  /// Each time it (re)starts: what it keeps in memory only (the clip keys,
  /// ADR 0035) has to be given again.
  Stream<PhoneHubInfo> get started;

  /// Starts it in its mode (or answers for the running one).
  Future<PhoneHubInfo> start();

  /// Restarts it when nothing answers on its port any more (iOS can close a
  /// listening socket while the app is in the background), or when it never
  /// started. True when it restarted it, so a failed request can be tried
  /// again.
  Future<bool> revive();

  /// The phone's network changed, or the app came back to the front
  /// (ADR 0048): every camera that isn't online shows as connecting and is
  /// tried again now, not at the end of its backoff. Never throws.
  Future<void> networkChanged();

  /// Makes it the hub of the home, or this phone's only again: the same hub
  /// (cameras, pairing) restarts in that mode.
  Future<PhoneHubInfo> setHome({required bool home});

  /// A pairing link for it (10 minutes).
  Future<String> pairLink();

  /// Forgets every paired device, so this app pairs as owner again (it
  /// lost its own pairing, but the hub kept its cameras).
  Future<void> unpairAll();

  /// Its cameras as requests that add them to another hub, passwords
  /// included ("Move to a hub").
  Future<List<AddCameraRequest>> exportCameras();

  /// Stops it, keeping everything (a computer's Quit, ADR 0109).
  Future<void> stop();

  /// Stops it and deletes its data: cameras, their passwords and clips.
  Future<void> erase();
}

/// The ports the hub inside the app listens on. Fixed, so the app's own
/// pairing (`127.0.0.1:<api>`) stays good between launches and other
/// devices keep reaching the hub of the home.
class PhoneHubPorts {
  const PhoneHubPorts(this.api, this.udp);

  /// Phones: their own, so they never meet a hub's.
  static const phone = PhoneHubPorts(47443, 47555);

  /// A computer (ADR 0109): a hub's own, 8443 and 8555, so its firewall
  /// rules, a VPN's and the standalone hub's docs are the same, and one
  /// computer runs one hub (the port and `hub.lock`).
  static const computer = PhoneHubPorts(8443, 8555);

  final int api;
  final int udp;
}

/// Where the desktop hub keeps its data (ADR 0109), never the standalone
/// hub's folder (its database is plain, this one sealed):
/// `~/Library/Application Support/com.mycamstead.app/hub`,
/// `%LOCALAPPDATA%\Camstead App\hub`, `$XDG_DATA_HOME/camstead/hub`
/// (`~/.local/share` without it). Null without the variable it needs.
String? desktopHubDir(AppOs os, Map<String, String> env) {
  String? v(String name) {
    final value = env[name];
    return value == null || value.isEmpty ? null : value;
  }

  return switch (os) {
    AppOs.macos => switch (v('HOME')) {
      final home? => '$home/Library/Application Support/com.mycamstead.app/hub',
      null => null,
    },
    AppOs.windows => switch (v('LOCALAPPDATA')) {
      final local? => '$local\\Camstead App\\hub',
      null => null,
    },
    AppOs.linux => switch ((v('XDG_DATA_HOME'), v('HOME'))) {
      (final data?, _) => '$data/camstead/hub',
      (null, final home?) => '$home/.local/share/camstead/hub',
      _ => null,
    },
    AppOs.android || AppOs.ios => null,
  };
}

/// The hub in the bundled library. Built where the app runs natively (the
/// DI module); [available] is whether the library loads, asked once.
class NativePhoneHub implements PhoneHub {
  NativePhoneHub({
    required LocalPrefs prefs,
    required PhoneHubKey key,
    HubKeepAlive keepAlive = const NoHubKeepAlive(),
    HubLibrary? library,
    this.ports = PhoneHubPorts.phone,
    Future<String> Function()? dataDir,
    bool Function()? keyring,
    this.cloudUrl,
  }) : _prefs = prefs,
       _key = key,
       _keepAlive = keepAlive,
       _library = library ?? HubLibrary.bundled,
       _dataDirOf = dataDir,
       _keyring = keyring;

  /// Phones' or a computer's.
  final PhoneHubPorts ports;
  int get apiPort => ports.api;
  int get udpPort => ports.udp;

  final LocalPrefs _prefs;
  final HubKeepAlive _keepAlive;
  final HubLibrary _library;

  /// Where its data lives (a computer's own folder); the app's support
  /// folder's `phone-hub` when null.
  final Future<String> Function()? _dataDirOf;

  /// Linux keeps the key in the Secret Service: without one (false), the
  /// hub can't seal its secrets, so it's off (ADR 0109).
  final bool Function()? _keyring;

  /// There's no keyring for its key now (Linux without a Secret Service).
  @override
  bool get needsKeyring => !(_keyring?.call() ?? true);

  /// Seals its camera passwords and other secrets (ADR 0044).
  final PhoneHubKey _key;
  final _started = StreamController<PhoneHubInfo>.broadcast();

  @override
  Stream<PhoneHubInfo> get started => _started.stream;

  /// What "Camstead cloud" points to in this build (the hub's own default
  /// when null).
  final String? cloudUrl;

  @override
  bool get available => _library.loads && !needsKeyring;

  @override
  bool get unsupported => !available;

  /// What every call into the library is refused with when it doesn't load.
  static const _cantRun = PhoneHubException("this device can't run the hub");

  /// [call] off the UI thread, or [_cantRun] when the library doesn't load.
  Future<T> _native<T>(T Function() call) =>
      available ? Isolate.run(call) : Future.error(_cantRun);

  @override
  String? get hubId => _prefs.getString(LocalPrefs.kPhoneHub);

  @override
  bool get canBeHome => available && _keepAlive.available;

  @override
  bool get home =>
      canBeHome && (_prefs.getBool(LocalPrefs.kPhoneHubHome) ?? false);

  Future<String> _dataDir() async =>
      await _dataDirOf?.call() ??
      '${(await getApplicationSupportDirectory()).path}/phone-hub';

  /// With [secretKey] only for the hub itself: the service gets the config
  /// without it (it keeps the config for reboots, and reads the key from
  /// the Keystore itself).
  Future<String> _config({required bool home, String? secretKey}) async =>
      PhoneHubNative.config(
        dataDir: await _dataDir(),
        apiPort: apiPort,
        udpPort: udpPort,
        home: home,
        cloudUrl: cloudUrl,
        secretKey: secretKey,
      );

  Future<PhoneHubInfo> _run({required bool home}) async {
    // Before the key: a phone that can't run the hub never makes one.
    if (!available) throw _cantRun;
    final keyed = await _config(
      home: home,
      secretKey: PhoneHubKey.encode(await _key.obtain()),
    );
    final took = Stopwatch()..start();
    // The call blocks while the hub opens its database (and stops the one
    // running in the other mode): off the UI thread.
    final info = PhoneHubInfo.fromJson(
      await Isolate.run(() => PhoneHubNative.start(keyed)),
    );
    await _prefs.setString(LocalPrefs.kPhoneHub, info.hubId);
    _started.add(info);
    // The service holds the same hub when the app closes, and starts it
    // again after a reboot.
    if (home) await _keepAlive.start(await _config(home: home));
    Log.i(
      'phone-hub',
      'running at ${info.address}${home ? ' (home, ${info.lan.join(', ')})' : ''} '
          '${info.sealed ? 'sealed ' : ''}in ${took.elapsedMilliseconds} ms',
    );
    return info;
  }

  @override
  Future<PhoneHubInfo> start() => _run(home: home);

  Future<bool>? _reviving;

  @override
  Future<bool> revive() =>
      _reviving ??= _revive().whenComplete(() => _reviving = null);

  Future<bool> _revive() async {
    // Nothing answers while Use as hub restarts it on purpose: a revive
    // then would start it again in the mode being left (seen on a Mac,
    // 2026-10-27).
    if (!available || hubId == null || _switching > 0) return false;
    if (await _answers()) return false;
    Log.w('phone-hub', 'nothing answers on $apiPort: restarting it');
    try {
      await Isolate.run(PhoneHubNative.stop);
      await _run(home: home);
      return true;
    } on Object catch (e) {
      Log.e('phone-hub', 'could not restart', e);
      return false;
    }
  }

  @override
  Future<void> networkChanged() async {
    if (!available || hubId == null) return;
    try {
      final down = await Isolate.run(PhoneHubNative.networkChanged);
      Log.i('phone-hub', 'network changed: $down cameras tried again now');
    } on Object catch (e) {
      // Not running (starting, stopped): it connects on its own then.
      Log.d('phone-hub', 'network change not passed on: $e');
    }
  }

  /// Something accepts connections on the hub's port.
  Future<bool> _answers() async {
    try {
      final s = await Socket.connect(
        InternetAddress.loopbackIPv4,
        apiPort,
        timeout: const Duration(milliseconds: 500),
      );
      s.destroy();
      return true;
    } on Object {
      return false;
    }
  }

  @override
  Future<PhoneHubInfo> setHome({required bool home}) async {
    if (home && !canBeHome) {
      throw const PhoneHubException("this phone can't keep a hub running");
    }
    Log.i('phone-hub', home ? 'use as hub: on' : 'use as hub: off');
    _switching++;
    try {
      final info = await _run(home: home);
      await _prefs.setBool(LocalPrefs.kPhoneHubHome, value: home);
      if (!home) await _keepAlive.stop();
      return info;
    } finally {
      _switching--;
    }
  }

  /// Use as hub is restarting it in the other mode.
  var _switching = 0;

  @override
  Future<String> pairLink() => _native(PhoneHubNative.pairLink);

  @override
  Future<void> unpairAll() => _native(PhoneHubNative.unpairAll);

  @override
  Future<List<AddCameraRequest>> exportCameras() async => [
    for (final c in await _native(PhoneHubNative.exportCameras))
      AddCameraRequest.fromJson(c),
  ];

  @override
  Future<void> stop() async {
    if (!_library.loads) return;
    // Continuous recordings close their segments, sockets close.
    await Isolate.run(PhoneHubNative.stop);
    Log.i('phone-hub', 'stopped');
  }

  @override
  Future<void> erase() async {
    await _keepAlive.stop();
    // Without the library nothing runs: its data and pairing still go.
    if (available) {
      // Otherwise the cameras would keep posting alerts through the cloud
      // for a hub this phone no longer knows.
      try {
        await Isolate.run(PhoneHubNative.stopCloudAlerts);
      } on Object catch (e) {
        Log.w('phone-hub', 'alerts through the cloud not stopped', e);
      }
      await Isolate.run(PhoneHubNative.stop);
    }
    final dir = Directory(await _dataDir());
    if (dir.existsSync()) await dir.delete(recursive: true);
    await _prefs.remove(LocalPrefs.kPhoneHub);
    await _prefs.remove(LocalPrefs.kPhoneHubHome);
  }
}

/// The active hub runs inside this app.
bool isPhoneHub(PhoneHub phone, String? hubId) =>
    hubId != null && phone.hubId == hubId;

/// No hub inside the app: desktop builds and tests, where nothing offers it
/// (a phone whose library doesn't load is [NativePhoneHub.unsupported]).
class UnavailablePhoneHub implements PhoneHub {
  const UnavailablePhoneHub();

  @override
  bool get available => false;

  @override
  bool get unsupported => false;

  @override
  bool get needsKeyring => false;

  @override
  String? get hubId => null;

  @override
  bool get canBeHome => false;

  @override
  Stream<PhoneHubInfo> get started => const Stream.empty();

  @override
  bool get home => false;

  @override
  Future<bool> revive() async => false;

  @override
  Future<void> networkChanged() async {}

  @override
  Future<PhoneHubInfo> start() =>
      Future.error(const PhoneHubException('not in this build'));

  @override
  Future<PhoneHubInfo> setHome({required bool home}) =>
      Future.error(const PhoneHubException('not in this build'));

  @override
  Future<String> pairLink() =>
      Future.error(const PhoneHubException('not in this build'));

  @override
  Future<void> unpairAll() async {}

  @override
  Future<List<AddCameraRequest>> exportCameras() async => const [];

  @override
  Future<void> stop() async {}

  @override
  Future<void> erase() async {}
}
