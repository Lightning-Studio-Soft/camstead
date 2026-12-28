import 'dart:async';

import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/presence/home_fence.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:flutter/foundation.dart';

typedef HubOpener = HubRepository Function(
  PairedHub hub,
  String token, {
  required void Function(HubAddress) onAddressChanged,
  required void Function() onUnauthorized,
  required void Function(PairedHub learned) onReachChanged,
});

/// Which hub the app shows. Several hubs can be paired; one is active (or
/// the demo hub). The router redirects on [hasHub]; the tab shell is keyed
/// by [generation] so every screen rebuilds against a new hub.
class HubSessions extends ChangeNotifier {
  HubSessions({
    required HubStore store,
    required LocalPrefs prefs,
    required HubOpener open,
    required HubRepository Function() openDemo,
    HubCacheStore? cache,
    EventThumbs? thumbs,
  }) : _store = store,
       _cache = cache,
       _thumbs = thumbs,
       _prefs = prefs,
       _open = open,
       _openDemo = openDemo;

  final HubStore _store;
  final LocalPrefs _prefs;
  final HubOpener _open;
  final HubRepository Function() _openDemo;

  /// What this phone keeps of each hub's reads (ADR 0120): dropped when
  /// the hub is forgotten or this phone's role on it changes.
  final HubCacheStore? _cache;

  /// The pictures kept in memory for each hub: dropped with the hub.
  final EventThumbs? _thumbs;

  List<PairedHub> _hubs = const [];
  HubRepository? _active;
  String? _activeId;
  var _demo = false;
  var _generation = 0;

  /// The hub was removed from this phone by the hub itself (401); the app
  /// shows a toast.
  final ValueNotifier<String?> removedHubName = ValueNotifier(null);

  List<PairedHub> get hubs => _hubs;
  HubRepository? get active => _active;
  bool get hasHub => _active != null;
  bool get isDemo => _demo;
  int get generation => _generation;

  PairedHub? get activeHub {
    for (final h in _hubs) {
      if (h.id == _activeId) return h;
    }
    return null;
  }

  /// The repository of the active hub. Screens only exist while one is
  /// active (router redirect), so this never throws there.
  HubRepository get require =>
      _active ?? (throw StateError('no active hub (router should redirect)'));

  /// The hubs this phone can open. An iPhone's backup carries the list to a
  /// new phone, but not the tokens (they're in the Keychain): a hub without
  /// its token isn't on this phone, so signing in rejoins it or asks its owner
  /// (contracts/homes.md §2, §2a). Its row stays until then.
  Future<void> load() async {
    final rows = await _store.all();
    final here = await Future.wait(rows.map((h) => _store.hasToken(h.id)));
    _hubs = [
      for (final (i, h) in rows.indexed)
        if (here[i]) h,
    ];
    if (_prefs.getBool(LocalPrefs.kDemoMode) ?? false) {
      await _activate(demo: true);
      return;
    }
    final saved = _prefs.getString(LocalPrefs.kActiveHub);
    final pick =
        _hubs.where((h) => h.id == saved).firstOrNull ?? _hubs.firstOrNull;
    if (pick != null) await _activate(hub: pick);
  }

  Future<void> _activate({PairedHub? hub, bool demo = false}) async {
    final old = _active;
    _active = null;
    _activeId = null;
    _demo = false;
    if (demo) {
      _active = _openDemo();
      _demo = true;
    } else if (hub != null) {
      final token = await _store.token(hub.id);
      if (token != null) {
        _activeId = hub.id;
        _active = _open(
          hub,
          token,
          onAddressChanged: (a) => unawaited(_addressChanged(hub.id, a)),
          onUnauthorized: () => unawaited(_unauthorized(hub.id)),
          onReachChanged: (learned) => unawaited(_reachChanged(learned)),
        );
      }
    }
    _active?.connect();
    _generation++;
    notifyListeners();
    // Screens of the old hub close their cubits as they unmount; a call
    // still in flight on the old repository just fails and is ignored.
    if (old != null) unawaited(Future.microtask(old.dispose));
  }

  Future<void> _addressChanged(String hubId, HubAddress address) async {
    await _store.setLastAddress(hubId, address);
    _hubs = [
      for (final h in _hubs)
        if (h.id == hubId) h.copyWith(lastAddress: address) else h,
    ];
  }

  /// The hub reported new addresses, another helper, or a new role for
  /// this phone.
  Future<void> _reachChanged(PairedHub learned) async {
    final before = _hubs.where((h) => h.id == learned.id).firstOrNull;
    await _store.setReach(learned);
    await HomeFence.refreshHub(_prefs, learned);
    _hubs = [
      for (final h in _hubs)
        if (h.id == learned.id)
          learned.copyWith(name: h.name, lastAddress: h.lastAddress)
        else
          h,
    ];
    // A new role changes what every screen may show: rebuild them.
    if (before != null &&
        before.role != learned.role &&
        _activeId == learned.id &&
        !_demo) {
      await _cache?.clear(learned.id);
      await _activate(hub: activeHub);
    }
  }

  Future<void> _unauthorized(String hubId) async {
    final name = _hubs.where((h) => h.id == hubId).firstOrNull?.name;
    await forget(hubId);
    removedHubName.value = name;
  }

  /// Whether this phone keeps a hub with [hubId] pinned to a certificate
  /// other than [fingerprint]. A pairing link or a scan never replaces it:
  /// a hub that claims another's id gets nothing (2026-12-10).
  /// A real hub whose certificate changed (a reinstall that kept its id) is
  /// forgotten in Settings → Hub first, then paired again.
  bool pinnedElsewhere(String hubId, String fingerprint) =>
      _hubs.any((h) => h.id == hubId && h.fingerprint != fingerprint);

  /// Saves a newly paired hub and shows it. False, saving nothing, when
  /// this phone has the hub's id pinned to another certificate
  /// ([pinnedElsewhere]); re-pairing the same hub replaces its entry. A
  /// rejoin checked through the account ([replaceOther]) may replace it.
  Future<bool> addPaired(
    PairedHub hub,
    String token, {
    bool replaceOther = false,
  }) async {
    if (!replaceOther && pinnedElsewhere(hub.id, hub.fingerprint)) {
      return false;
    }
    // A new pairing may come with another role: nothing kept carries over.
    await _cache?.clear(hub.id);
    await _store.save(hub, token);
    _hubs = [..._hubs.where((h) => h.id != hub.id), hub];
    await _prefs.setBool(LocalPrefs.kDemoMode, value: false);
    await _prefs.setString(LocalPrefs.kActiveHub, hub.id);
    await _activate(hub: hub);
    return true;
  }

  /// A restored hub took this one's place (contracts/homes.md §4): the
  /// fresh hub [oldId] restarted as [hub], with a new pairing for this
  /// phone. Forgets [oldId] and shows [hub].
  Future<void> replace(String oldId, PairedHub hub, String token) async {
    await _cache?.clear(oldId);
    await _cache?.clear(hub.id);
    if (oldId != hub.id) await _store.remove(oldId);
    await _store.save(hub, token);
    _hubs = [..._hubs.where((h) => h.id != oldId && h.id != hub.id), hub];
    await _prefs.setBool(LocalPrefs.kDemoMode, value: false);
    await _prefs.setString(LocalPrefs.kActiveHub, hub.id);
    await _activate(hub: hub);
  }

  /// Runs [run] with a paired hub's repository: the active one, or one
  /// opened for the call (approving a join request on another hub). Null
  /// when [hubId] isn't paired here.
  Future<T?> withHub<T>(
    String hubId,
    Future<T> Function(HubRepository hub) run,
  ) async {
    final active = _active;
    if (!_demo && _activeId == hubId && active != null) {
      return await run(active);
    }
    final hub = _hubs.where((h) => h.id == hubId).firstOrNull;
    if (hub == null) return null;
    final token = await _store.token(hub.id);
    if (token == null) return null;
    final repo = _open(
      hub,
      token,
      onAddressChanged: (a) => unawaited(_addressChanged(hub.id, a)),
      onUnauthorized: () {},
      onReachChanged: (_) {},
    );
    try {
      return await run(repo);
    } finally {
      await repo.dispose();
    }
  }

  Future<void> switchTo(String hubId) async {
    final hub = _hubs.where((h) => h.id == hubId).firstOrNull;
    if (hub == null || (hubId == _activeId && !_demo)) return;
    await _prefs.setBool(LocalPrefs.kDemoMode, value: false);
    await _prefs.setString(LocalPrefs.kActiveHub, hubId);
    await _activate(hub: hub);
  }

  /// The local name changed (owner renamed the hub).
  Future<void> renamed(String hubId, String name) async {
    await _store.rename(hubId, name);
    _hubs = [
      for (final h in _hubs)
        if (h.id == hubId) h.copyWith(name: name) else h,
    ];
    notifyListeners();
  }

  Future<void> startDemo() async {
    await _prefs.setBool(LocalPrefs.kDemoMode, value: true);
    await _activate(demo: true);
  }

  /// Leaves demo mode: back to the paired hub, or to Welcome.
  Future<void> leaveDemo() async {
    await _prefs.setBool(LocalPrefs.kDemoMode, value: false);
    await _activate(hub: _hubs.firstOrNull);
  }

  /// Forgets [hubId] on this phone and moves to another hub (or Welcome).
  Future<void> forget(String hubId) async {
    await _store.remove(hubId);
    await _cache?.clear(hubId);
    _thumbs?.clearHub(hubId);
    _hubs = _hubs.where((h) => h.id != hubId).toList();
    if (_activeId == hubId) {
      final next = _hubs.firstOrNull;
      if (next == null) {
        await _prefs.remove(LocalPrefs.kActiveHub);
      } else {
        await _prefs.setString(LocalPrefs.kActiveHub, next.id);
      }
      await _activate(hub: next);
    } else {
      notifyListeners();
    }
  }

  /// Dev menu reset: forget everything.
  Future<void> forgetAll() async {
    for (final h in [..._hubs]) {
      await _store.remove(h.id);
    }
    await _cache?.clearAll();
    _thumbs?.clear();
    _hubs = const [];
    await _prefs.setBool(LocalPrefs.kDemoMode, value: false);
    await _activate();
  }

  @override
  void dispose() {
    unawaited(_active?.dispose());
    removedHubName.dispose();
    super.dispose();
  }
}
