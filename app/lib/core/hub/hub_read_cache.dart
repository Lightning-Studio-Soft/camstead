import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:clock/clock.dart';

/// One read this phone keeps: the hub's JSON answer and when it came.
class CachedRead {
  CachedRead(this.body, this.at, this.size);

  final Json body;
  final DateTime at;

  /// The answer's size as JSON, for the bounds.
  final int size;

  /// Something changed on the hub since (a socket event): ask again even
  /// when [at] is recent.
  bool stale = false;
}

/// How this phone last reached the hub, remembered across launches
/// (ADR 0120): away from home it asks through the helper first.
enum LastRoute { lan, remote }

/// What this phone keeps of one paired hub's answers (ADR 0120): the JSON
/// of the reads screens open often, by path and query, in memory and in a
/// file in the app's support folder. Reads only, never anything secret
/// ([refuses]); bounded by [maxEntries] and [maxBytes], least recently used
/// first out.
///
/// The hub repository serves a read from here at once and asks the hub in
/// the background; a write drops the reads of what it changed ([wrote]).
class HubReadCache {
  HubReadCache({
    required this.hubId,
    File? file,
    Clock clock = const Clock(),
    this.maxEntries = 200,
    this.maxEntryBytes = 256 * 1024,
    this.maxBytes = 4 * 1024 * 1024,
    this.saveDelay = const Duration(milliseconds: 500),
  }) : _file = file,
       _clock = clock {
    ready = _load();
  }

  final String hubId;
  final File? _file;
  final Clock _clock;
  final int maxEntries;
  final int maxEntryBytes;
  final int maxBytes;
  final Duration saveDelay;

  /// Done once the file (if any) is read.
  late final Future<void> ready;

  final _entries = <String, CachedRead>{};
  var _bytes = 0;
  LastRoute? _route;
  Timer? _saving;
  var _cleared = false;

  /// Counts writes to the hub: an answer asked for before a write isn't
  /// kept (it may be from before the change).
  int get writes => _writes;
  var _writes = 0;

  int get length => _entries.length;

  /// When the newest saved read was fresh: the hub answered then.
  DateTime? get newest {
    DateTime? at;
    for (final e in _entries.values) {
      if (at == null || e.at.isAfter(at)) at = e.at;
    }
    return at;
  }

  int get bytes => _bytes;

  LastRoute? get lastRoute => _route;
  set lastRoute(LastRoute? r) {
    if (r == _route) return;
    _route = r;
    _scheduleSave();
  }

  /// The key of a read: its path and query, sorted.
  static String keyOf(String path, [Map<String, dynamic>? query]) {
    final q = {
      for (final e in (query ?? const <String, dynamic>{}).entries)
        if (e.value != null) e.key: '${e.value}',
    };
    if (q.isEmpty) return path;
    final keys = q.keys.toList()..sort();
    return '$path?${keys.map((k) => '$k=${q[k]}').join('&')}';
  }

  /// The resource a path belongs to: `/v1/cameras/abc/ptz` → `cameras`.
  static String rootOf(String path) {
    final segments = Uri.parse(path).pathSegments;
    if (segments.length < 2) return segments.firstOrNull ?? '';
    return segments[1];
  }

  /// What a write to one resource also changes.
  static const _alsoChanges = <String, List<String>>{
    'groups': ['cameras', 'devices'],
    'join-requests': ['devices'],
    'invites': ['devices'],
    'pair': ['devices'],
    'cameras': ['events', 'clips', 'storage', 'hub'],
    'events': ['clips'],
    'clips': ['events', 'storage'],
    'mode': ['hub'],
    'cloud-recording': ['hub'],
  };

  /// JSON keys whose answer is never kept: secrets (AGENTS.md rule 3).
  static const _secretKeys = {
    'token',
    'accessToken',
    'refreshToken',
    'password',
    'cloudPassword',
    'secret',
    'clientSecret',
    'privateKey',
    'seed',
    'apiKey',
    'code',
    'pairingCode',
    'ticket',
    'credential',
    'credentials',
    'inviteUrl',
    'pairingLink',
    'key',
    'keys',
  };

  /// Paths never kept, whatever they answer.
  static const _secretRoots = {
    'invites',
    'pairing-codes',
    'pair',
    'join-requests',
    'ice',
    'cloud-recording',
    'live',
    'exports',
  };

  /// True when [body] at [key] must never be kept.
  static bool refuses(String key, Object? body) {
    if (_secretRoots.contains(rootOf(key.split('?').first))) return true;
    return _hasSecret(body);
  }

  static bool _hasSecret(Object? v) {
    if (v is Map) {
      for (final e in v.entries) {
        final k = e.key;
        final x = e.value;
        // Flags ("token": true, a catalog's "needs a token") are no secret.
        if (k is String &&
            _secretKeys.contains(k) &&
            ((x is String && x.isNotEmpty) || x is Map || x is List)) {
          return true;
        }
        if (_hasSecret(e.value)) return true;
      }
    } else if (v is List) {
      for (final x in v) {
        if (_hasSecret(x)) return true;
      }
    }
    return false;
  }

  /// The read at [key], or null. Counts as used.
  CachedRead? get(String key) {
    final e = _entries.remove(key);
    if (e != null) _entries[key] = e;
    return e;
  }

  /// The read at [key] without counting it as used.
  CachedRead? peek(String key) => _entries[key];

  /// Keeps [body] as the answer at [key]; false when it was refused (a
  /// secret, or too big).
  bool put(String key, Json body, {DateTime? at}) {
    if (_cleared) return false;
    if (refuses(key, body)) {
      Log.d('cache', 'not kept: $key');
      return false;
    }
    final size = jsonEncode(body).length;
    if (size > maxEntryBytes) return false;
    _remove(key);
    _entries[key] = CachedRead(body, at ?? _clock.now(), size);
    _bytes += size;
    while (_entries.length > maxEntries || _bytes > maxBytes) {
      _remove(_entries.keys.first);
    }
    _scheduleSave();
    return true;
  }

  void _remove(String key) {
    final e = _entries.remove(key);
    if (e != null) _bytes -= e.size;
  }

  /// Drops the read at [key].
  void drop(String key) {
    if (!_entries.containsKey(key)) return;
    _remove(key);
    _scheduleSave();
  }

  /// A write to [path]: drops every read of its resource and of the ones
  /// it changes, and any answer still on its way.
  void wrote(String path) {
    _writes++;
    final root = rootOf(path);
    // A restore replaces everything on the hub.
    if (root == 'hub' && path.contains('/restore')) {
      _dropWhere((_) => true);
      return;
    }
    final roots = {root, ...?_alsoChanges[root]};
    _dropWhere((key) => roots.contains(rootOf(key.split('?').first)));
  }

  void _dropWhere(bool Function(String key) test) {
    final gone = _entries.keys.where(test).toList();
    if (gone.isEmpty) return;
    gone.forEach(_remove);
    _scheduleSave();
  }

  /// Something changed on the hub: the reads of [roots] are asked again
  /// next time, still shown meanwhile.
  void changed(Iterable<String> roots) {
    final set = roots.toSet();
    for (final e in _entries.entries) {
      if (set.contains(rootOf(e.key.split('?').first))) e.value.stale = true;
    }
  }

  /// Forgets everything, the file too: the hub was forgotten, this device
  /// unpaired, or its role changed.
  Future<void> clear() async {
    _cleared = true;
    _saving?.cancel();
    _saving = null;
    _entries.clear();
    _bytes = 0;
    _route = null;
    final f = _file;
    if (f != null && f.existsSync()) {
      try {
        await f.delete();
      } on FileSystemException catch (e) {
        Log.w('cache', 'could not delete ${f.path}: $e');
      }
    }
  }

  /// After [clear]: keeps answers again (a new repository for the hub).
  void reopen() => _cleared = false;

  Future<void> _load() async {
    final f = _file;
    if (f == null || !f.existsSync()) return;
    try {
      final j = asJson(jsonDecode(await f.readAsString()));
      if (j['v'] != 1 || j['hub'] != hubId || _cleared) return;
      _route = switch (j['route']) {
        'lan' => LastRoute.lan,
        'remote' => LastRoute.remote,
        _ => null,
      };
      for (final e in asJsonList(j['reads'])) {
        final key = e['k'] as String;
        final body = asJson(e['b']);
        // Written by an older build that kept more: checked again.
        if (refuses(key, body)) continue;
        final size = jsonEncode(body).length;
        _entries[key] = CachedRead(body, parseTime(e['at']), size);
        _bytes += size;
      }
    } on Object catch (e) {
      Log.w('cache', 'unreadable, starting empty: $e');
      _entries.clear();
      _bytes = 0;
    }
  }

  void _scheduleSave() {
    if (_file == null || _cleared) return;
    _saving?.cancel();
    _saving = Timer(saveDelay, () => unawaited(flush()));
  }

  /// Writes the file now (tests; the app saves [saveDelay] after a change).
  Future<void> flush() async {
    _saving?.cancel();
    _saving = null;
    final f = _file;
    if (f == null || _cleared) return;
    final data = jsonEncode({
      'v': 1,
      'hub': hubId,
      'route': _route?.name,
      'reads': [
        for (final e in _entries.entries)
          {'k': e.key, 'at': formatTime(e.value.at), 'b': e.value.body},
      ],
    });
    try {
      await f.parent.create(recursive: true);
      final tmp = File('${f.path}.tmp');
      await tmp.writeAsString(data, flush: true);
      if (_cleared) {
        await tmp.delete();
        return;
      }
      await tmp.rename(f.path);
    } on FileSystemException catch (e) {
      Log.w('cache', 'could not save: $e');
    }
  }

  void dispose() {
    if (_saving != null) unawaited(flush());
  }
}

/// One [HubReadCache] per paired hub, shared by every repository opened
/// for it, each in a file in [dir]. [dir] null keeps them in memory only
/// (tests).
class HubCacheStore {
  HubCacheStore({this.dir, Clock clock = const Clock()}) : _clock = clock;

  final Directory? dir;
  final Clock _clock;
  final _caches = <String, HubReadCache>{};

  File? _fileFor(String hubId) {
    final d = dir;
    if (d == null) return null;
    final name = hubId.replaceAll(RegExp('[^A-Za-z0-9_-]'), '_');
    return File('${d.path}/$name.json');
  }

  /// The cache of [hubId], read from its file the first time.
  HubReadCache forHub(String hubId) {
    final existing = _caches[hubId];
    if (existing != null) {
      existing.reopen();
      return existing;
    }
    return _caches[hubId] = HubReadCache(
      hubId: hubId,
      file: _fileFor(hubId),
      clock: _clock,
    );
  }

  /// Forgets what this phone kept of [hubId].
  Future<void> clear(String hubId) async {
    final c = _caches.remove(hubId);
    if (c != null) {
      await c.clear();
      return;
    }
    final f = _fileFor(hubId);
    if (f != null && f.existsSync()) await f.delete();
  }

  /// Every hub's (the dev menu's reset).
  Future<void> clearAll() async {
    for (final id in [..._caches.keys]) {
      await clear(id);
    }
    final d = dir;
    if (d != null && d.existsSync()) await d.delete(recursive: true);
  }
}
