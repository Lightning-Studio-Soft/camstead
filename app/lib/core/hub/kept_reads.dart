import 'dart:async';

import 'package:camstead/core/hub/hub_repository.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// A cubit whose screen shows reads this phone keeps (ADR 0120): the first
/// load comes from the kept copy at once, and [reloadOnRefresh] loads again
/// when the hub's answer turns out different ([ReadsRefreshed]), and on
/// [StaleChanged] when asked to (a screen that words being offline).
///
/// Only for screens that show, not forms being edited: a load replaces
/// what is on screen.
mixin ReloadsKeptReads<S> on BlocBase<S> {
  StreamSubscription<HubUpdate>? _keptReads;

  void reloadOnRefresh(
    HubRepository hub,
    Future<void> Function() load, {
    bool onStale = false,
  }) {
    unawaited(_keptReads?.cancel());
    _keptReads = hub.updates.listen((u) {
      if (isClosed) return;
      if (u is ReadsRefreshed || (onStale && u is StaleChanged)) {
        unawaited(load());
      }
    });
  }

  @override
  Future<void> close() async {
    await _keptReads?.cancel();
    await super.close();
  }
}
