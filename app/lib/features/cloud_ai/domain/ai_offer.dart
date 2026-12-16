import 'dart:async';

import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:flutter/widgets.dart';

/// Whether the cloud offers Cloud AI now (ADR 0116): `GET /v1/ai`'s
/// `available`, true only when the cloud has the Claude key and the owner's
/// `ai/enabled` flag. Until it says so (signed out, never asked, no cloud),
/// Cloud AI isn't offered: no plan tab, no upsell, no settings page.
///
/// A failed read keeps what was known (a short outage doesn't hide a
/// feature in use); signing out forgets it. Asked again when the account
/// changes, when the app comes back (`resumes`) and when the plans screen
/// opens: the owner can switch Cloud AI on or off on the cloud at any time.
class AiOffer extends ChangeNotifier {
  AiOffer(
    this._cloud, {
    Stream<Object?>? accountChanges,
    Stream<Object?>? resumes,
  }) {
    _subs = [
      ?accountChanges?.listen((_) => unawaited(refresh())),
      ?resumes?.listen((_) => unawaited(refresh())),
    ];
  }

  final AiCloud _cloud;
  List<StreamSubscription<Object?>> _subs = const [];
  bool _offered = false;
  bool _disposed = false;

  bool get offered => _offered;

  Future<void> refresh() async {
    final r = await _cloud.status();
    if (_disposed) return;
    final next = r.when(
      ok: (s) => s.available,
      err: (f) => f.code != AiErrors.signedOut && _offered,
    );
    if (next != _offered) {
      _offered = next;
      notifyListeners();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    for (final s in _subs) {
      unawaited(s.cancel());
    }
    super.dispose();
  }
}

/// The app resuming (on a computer, its window coming forward): for
/// [AiOffer.new]'s `resumes`.
Stream<void> appResumes() {
  AppLifecycleListener? listener;
  late final StreamController<void> c;
  c = StreamController<void>(
    onListen: () =>
        listener = AppLifecycleListener(onResume: () => c.add(null)),
    onCancel: () => listener?.dispose(),
  );
  return c.stream;
}
