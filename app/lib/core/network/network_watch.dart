import 'dart:async';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';

/// The phone's network settled after a change, or the app came back to the
/// front (ADR 0048).
class NetworkChange extends Equatable {
  const NetworkChange({
    required this.from,
    required this.to,
    this.resumed = false,
  });

  final PhoneNetwork from;
  final PhoneNetwork to;

  /// Only the app coming back: the network may be the same as before.
  final bool resumed;

  /// There's a network to try the cameras on again.
  bool get reconnects => to != PhoneNetwork.none;

  @override
  List<Object?> get props => [from, to, resumed];
}

/// Follows the phone's network and says once each time it settles on
/// something new, so a flapping Wi-Fi doesn't make the hub reconnect over
/// and over (ADR 0048).
///
/// Reports within [settle] of each other are one change, said [settle]
/// after the last (or [maxWait] after the first, if it keeps flapping). A
/// change that came back where it started within that time (Wi-Fi, gone,
/// Wi-Fi again) still counts: connections made before it are likely dead.
/// [resumed] (the app back in front) is said the same way. Timers only, no
/// clock: tests drive it with fake_async.
class NetworkWatch {
  NetworkWatch({
    required NetworkSource source,
    this.settle = const Duration(milliseconds: 700),
    this.maxWait = const Duration(seconds: 3),
  }) : _source = source;

  final NetworkSource _source;
  final Duration settle;
  final Duration maxWait;

  // Until the system says, assume Wi-Fi: nothing reads as away from home
  // because the answer is late.
  final _network = ValueNotifier<PhoneNetwork>(PhoneNetwork.wifi);
  final _changes = StreamController<NetworkChange>.broadcast();
  final _returns = StreamController<void>.broadcast(sync: true);
  StreamSubscription<PhoneNetwork>? _sub;
  Timer? _quiet;
  Timer? _cap;

  /// What the network settled on last (null until the system first says).
  PhoneNetwork? _settled;

  /// The latest report in the window.
  PhoneNetwork? _latest;

  /// Something in the window wasn't [_settled].
  var _moved = false;
  var _resumed = false;

  /// What the phone is on, as last settled.
  ValueListenable<PhoneNetwork> get network => _network;

  /// Each settled change (and each return to the front). Broadcast.
  Stream<NetworkChange> get changes => _changes.stream;

  /// The app came back to the front, said at once ([changes] waits for the
  /// network to settle): what the screens ask next needs a link that works.
  Stream<void> get returns => _returns.stream;

  Future<void> start() async {
    if (_sub != null) return;
    _sub = _source.changes.listen(_reported);
    final now = await _source.current();
    // The first report is what it is, not a change.
    if (_settled == null) _know(now);
  }

  void _know(PhoneNetwork n) {
    _settled = n;
    _network.value = n;
  }

  void _reported(PhoneNetwork n) {
    if (_settled == null) {
      _know(n);
      return;
    }
    _latest = n;
    if (n != _settled) _moved = true;
    _arm();
  }

  /// The app came back to the front: the cameras are tried again too.
  void resumed() {
    _returns.add(null);
    if (_settled == null) return;
    _resumed = true;
    _arm();
  }

  void _arm() {
    _quiet?.cancel();
    _quiet = Timer(settle, _fire);
    _cap ??= Timer(maxWait, _fire);
  }

  void _fire() {
    _quiet?.cancel();
    _cap?.cancel();
    _quiet = null;
    _cap = null;
    final from = _settled;
    if (from == null) return;
    final to = _latest ?? from;
    final moved = _moved || to != from;
    final resumed = _resumed;
    _latest = null;
    _moved = false;
    _resumed = false;
    _know(to);
    if (!moved && !resumed) return;
    if (moved) Log.i('network', '${from.name} → ${to.name}');
    if (!_changes.isClosed) {
      _changes.add(NetworkChange(from: from, to: to, resumed: !moved));
    }
  }

  Future<void> dispose() async {
    _quiet?.cancel();
    _cap?.cancel();
    await _sub?.cancel();
    await _changes.close();
    await _returns.close();
    _network.dispose();
  }
}
