import 'dart:async';

import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/storage/local_prefs.dart';

typedef RendezvousAsker = Future<({bool answered, Uri? named})> Function(
  String helperBase,
);

/// Where each helper's rendezvous was last, kept between launches: asking
/// the helper (`GET /v1/helper`) first cost every cold start away from home
/// a round trip over a new connection. The kept one is used at once and
/// asked for again in the background; one that can't be reached is asked
/// for again before giving up ([rediscover]).
class RendezvousMemory {
  RendezvousMemory(this._prefs, {RendezvousAsker? ask})
    : _ask = ask ?? askRendezvous;

  final LocalPrefs _prefs;
  final RendezvousAsker _ask;
  final _asking = <String, Future<Uri?>>{};

  /// Helpers asked since the app started.
  final _asked = <String>{};

  /// The kept rendezvous, else what the helper says, else the helper's own
  /// path. Throws [FormatException] for an unusable helper URL.
  Future<Uri> resolve(String helperBase) async {
    final fallback = rendezvousUri(helperBase);
    final kept = _kept(helperBase);
    if (kept == null) return await _refresh(helperBase) ?? fallback;
    if (!_asked.contains(helperBase)) unawaited(_refresh(helperBase));
    return kept;
  }

  /// What the helper says now: the kept one couldn't be reached.
  Future<Uri> rediscover(String helperBase) async =>
      await _refresh(helperBase) ??
      _kept(helperBase) ??
      rendezvousUri(helperBase);

  /// As strict as a fresh answer, and never plain for an `https` helper.
  Uri? _kept(String helperBase) {
    final uri = namedRendezvous(
      _prefs.getString(LocalPrefs.rendezvous(helperBase)),
    );
    if (uri == null) return null;
    final secure = rendezvousUri(helperBase).scheme == 'wss';
    return secure && uri.scheme != 'wss' ? null : uri;
  }

  Future<Uri?> _refresh(String helperBase) => _asking[helperBase] ??= () async {
    try {
      final said = await _ask(helperBase);
      final key = LocalPrefs.rendezvous(helperBase);
      if (said.answered) _asked.add(helperBase);
      if (said.named case final named?) {
        await _prefs.setString(key, '$named');
      } else if (said.answered) {
        await _prefs.remove(key);
      }
      return said.named;
    } finally {
      unawaited(_asking.remove(helperBase));
    }
  }();
}
