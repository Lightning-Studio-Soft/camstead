import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';

/// [RecordingPurchases] through the phone's store and Camstead cloud, as
/// every other plan is bought (contracts/purchases.md): [PlansCubit] opens
/// the store's sheet for the `recording.tier.<cents>` product with the
/// account id, sends what the store gave to the cloud, and finishes the
/// transaction. A new tier in the "Cloud recording" group replaces the one
/// held (the stores prorate the upgrade or downgrade).
class PlansRecordingPurchases implements RecordingPurchases {
  PlansRecordingPurchases(this._plans, {Duration? timeout})
    : _timeout = timeout ?? const Duration(minutes: 15);

  final PlansCubit _plans;

  /// How long the store's sheet may stay open.
  final Duration _timeout;

  @override
  Future<Result<RecordingPurchase>> switchTo(String productId) async {
    final before = _plans.state.effectId;
    // Listen first: the outcome can arrive before `buy` returns. The
    // purchase is under way while `busy` names it, and over when it clears.
    var started = false;
    final done = Completer<PlansState>();
    final sub = _plans.stream.listen((s) {
      if (s.busy == productId) started = true;
      if (started && s.busy == null && !done.isCompleted) done.complete(s);
    });
    _plans.wordedElsewhere = true;
    try {
      await _plans.buy(productId);
      final PlansState? s;
      if (!started) {
        // Never opened (signed out, another purchase under way).
        s = _plans.state.effectId != before ? _plans.state : null;
        if (s == null) {
          return const Err(AppFailure(FailureKind.unknown, code: 'busy'));
        }
      } else {
        s = await done.future
            .then<PlansState?>((s) => s)
            .timeout(_timeout, onTimeout: () => null);
      }
      // Closed with nothing to say: the sheet was cancelled.
      if (s == null || s.effectId == before) {
        return Ok(RecordingPurchase(productId: productId, completed: false));
      }
      return _outcome(productId, s);
    } finally {
      _plans.wordedElsewhere = false;
      await sub.cancel();
    }
  }

  Result<RecordingPurchase> _outcome(String productId, PlansState s) {
    return switch (s.effect) {
      PlansEffect.purchased || PlansEffect.moved => Ok(
        RecordingPurchase(productId: productId, completed: true),
      ),
      PlansEffect.pending => Ok(
        RecordingPurchase(productId: productId, completed: false),
      ),
      PlansEffect.signInFirst => const Err(
        AppFailure(FailureKind.unknown, code: RecordingErrors.signedOut),
      ),
      _ => Err(
        s.failure ?? const AppFailure(FailureKind.unknown, code: 'store'),
      ),
    };
  }

  /// The store's own subscription settings (cancel, change payment).
  @override
  Future<void> manage() => Links.open(
    PlatformCaps.current.isIOS
        ? Uri.parse('https://apps.apple.com/account/subscriptions')
        : Uri.parse(
            'https://play.google.com/store/account/subscriptions'
            '?package=com.mycamstead.app',
          ),
  );
}
