import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:clock/clock.dart';
import 'package:flutter/foundation.dart';

/// The newest desktop release, as `release.json` says
/// (`app/release/sums.sh`; fixture `contracts/fixtures/updates/release.json`).
@immutable
class AppRelease {
  const AppRelease({
    required this.version,
    required this.build,
    required this.platforms,
  });

  /// [text] as a release, or null when it isn't one (anything else on the
  /// server, a version with letters in it).
  static AppRelease? parse(String text) {
    try {
      return fromJson(jsonDecode(text));
    } on FormatException {
      return null;
    }
  }

  static AppRelease? fromJson(Object? json) {
    if (json is! Map<String, Object?>) return null;
    final version = json['version'];
    final build = json['build'] ?? 0;
    final files = json['files'];
    if (version is! String || _parts(version) == null) return null;
    if (build is! int || build < 0 || files is! List<Object?>) return null;
    return AppRelease(
      version: version,
      build: build,
      platforms: [
        for (final f in files)
          if (f is Map<String, Object?>)
            if (f['platform'] case final String p) p,
      ],
    );
  }

  /// `0.1.0`.
  final String version;

  /// The build number (pubspec's `+23`).
  final int build;

  /// Each download's platform: `macos-universal`, `windows-x86_64`,
  /// `linux-x86_64`.
  final List<String> platforms;

  /// It has a download for [os].
  bool hasDownloadFor(AppOs os) =>
      platforms.any((p) => p.split('-').first == os.name);

  /// Newer than the running app's [version] and [build]: the version's
  /// numbers first, then the build. An unreadable running version is never
  /// older.
  bool isNewerThan(String version, int build) {
    final mine = _parts(version);
    final theirs = _parts(this.version);
    if (mine == null || theirs == null) return false;
    for (var i = 0; i < 4; i++) {
      final a = i < theirs.length ? theirs[i] : 0;
      final b = i < mine.length ? mine[i] : 0;
      if (a != b) return a > b;
    }
    return this.build > build;
  }

  Map<String, Object?> toJson() => {
    'version': version,
    'build': build,
    'files': [
      for (final p in platforms) {'platform': p},
    ],
  };

  /// `1.2.3` as numbers (one to four of them), or null.
  static List<int>? _parts(String version) {
    if (!RegExp(r'^\d{1,6}(\.\d{1,6}){0,3}$').hasMatch(version)) return null;
    return version.split('.').map(int.parse).toList();
  }

  @override
  bool operator ==(Object other) =>
      other is AppRelease &&
      other.version == version &&
      other.build == build &&
      listEquals(other.platforms, platforms);

  @override
  int get hashCode => Object.hash(version, build, Object.hashAll(platforms));
}

/// Reads [url] as text: only a 200 answer, at most 256 KB, no redirects.
typedef ReleaseFetch = Future<String?> Function(Uri url);

/// "Update available" on a computer (ADR 0109, packaging): reads
/// `release.json` from mycamstead.com at most once a day while the app
/// runs, and Settings shows a row when it names a newer version with a
/// download for this OS. It reads nothing else and sends nothing but the
/// request. A failed read is silent (root rule 1) and waits a day like a
/// good one. No installer runs: the row opens the download page.
class AppUpdates extends ChangeNotifier {
  AppUpdates({
    required LocalPrefs prefs,
    required Clock clock,
    required String version,
    required int build,
    required AppOs os,
    Uri? url,
    ReleaseFetch? fetch,
  }) : _prefs = prefs,
       _clock = clock,
       _version = version,
       _build = build,
       _os = os,
       _url = url,
       _fetch = fetch ?? fetchRelease;

  /// Between two reads.
  static const every = Duration(days: 1);

  /// How often a running app asks itself whether a day has passed.
  static const tick = Duration(hours: 1);

  /// The longest a read may take.
  static const timeout = Duration(seconds: 20);

  final LocalPrefs _prefs;
  final Clock _clock;
  final String _version;
  final int _build;
  final AppOs _os;
  final Uri? _url;
  final ReleaseFetch _fetch;
  AppRelease? _latest;
  Timer? _timer;
  bool _busy = false;

  /// The newer release this computer can download, or null.
  AppRelease? get available {
    final latest = _latest;
    if (latest == null) return null;
    if (!latest.hasDownloadFor(_os)) return null;
    return latest.isNewerThan(_version, _build) ? latest : null;
  }

  /// The last answer at once (no network), a read if a day has passed,
  /// then the same check every [tick] while the app runs.
  void start() {
    // Phones (the stores update them), tests, builds without UPDATE_URL.
    if (_url == null) return;
    _latest = AppRelease.fromJson(_cached());
    if (_latest != null) notifyListeners();
    unawaited(check());
    _timer ??= Timer.periodic(tick, (_) => unawaited(check()));
  }

  /// Reads `release.json` unless the last read was less than [every] ago.
  Future<void> check() async {
    final url = _url;
    if (url == null || _busy) return;
    final now = _clock.now();
    final last = DateTime.tryParse(
      _prefs.getString(LocalPrefs.kUpdateCheckedAt) ?? '',
    );
    // A clock set back reads again.
    if (last != null && !last.isAfter(now) && now.difference(last) < every) {
      return;
    }
    _busy = true;
    try {
      await _prefs.setString(
        LocalPrefs.kUpdateCheckedAt,
        now.toUtc().toIso8601String(),
      );
      final text = await _fetch(url).timeout(timeout);
      final release = text == null ? null : AppRelease.parse(text);
      if (release == null) return;
      await _prefs.setString(
        LocalPrefs.kUpdateLatest,
        jsonEncode(release.toJson()),
      );
      final before = available;
      _latest = release;
      if (available != before) notifyListeners();
    } on Object catch (e) {
      Log.i('updates', 'no release.json ($e)');
    } finally {
      _busy = false;
    }
  }

  Object? _cached() {
    final text = _prefs.getString(LocalPrefs.kUpdateLatest);
    if (text == null) return null;
    try {
      return jsonDecode(text);
    } on FormatException {
      return null;
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _timer = null;
    super.dispose();
  }
}

/// [ReleaseFetch] over HTTPS with the system's certificates.
Future<String?> fetchRelease(Uri url) async {
  final client = HttpClient()..connectionTimeout = const Duration(seconds: 10);
  try {
    final request = await client.getUrl(url);
    request.followRedirects = false;
    final response = await request.close();
    if (response.statusCode != HttpStatus.ok) {
      await response.drain<void>();
      return null;
    }
    final bytes = <int>[];
    await for (final chunk in response) {
      bytes.addAll(chunk);
      if (bytes.length > 256 * 1024) return null;
    }
    return utf8.decode(bytes);
  } finally {
    client.close(force: true);
  }
}
