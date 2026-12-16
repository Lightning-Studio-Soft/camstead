import 'package:camstead/core/errors/result.dart';
import 'package:equatable/equatable.dart';

/// How a purchase of a recording tier ended.
class RecordingPurchase extends Equatable {
  const RecordingPurchase({required this.productId, required this.completed});

  /// `recording.tier.<cents>`.
  final String productId;

  /// The store confirmed it (false: the person cancelled the store's sheet,
  /// or it waits for approval).
  final bool completed;

  @override
  List<Object?> get props => [productId, completed];
}

/// Buying a cloud recording tier: the one seam between cloud recording and
/// the store purchases built in phase 4a.
///
/// At merge, wire this to the purchases work's `PlanPurchases`: an adapter
/// whose [switchTo] buys `productId` (a `recording.tier.<cents>` product of
/// the "Cloud recording" subscription group, contracts/plans.md) for the
/// signed-in account, carrying the account id (Apple `appAccountToken`,
/// Google `obfuscatedAccountId`), as an upgrade or downgrade of the current
/// recording subscription when there is one (the stores prorate), and
/// answers once the cloud has verified the receipt; [manage] opens the
/// store's subscription settings (cancel). Register it in
/// `registerCloudRecording` in place of [FakeRecordingPurchases]. The plan
/// itself is already saved in the cloud (`PUT /v1/recording/cameras/…`)
/// before [switchTo] runs, so a cancelled purchase leaves it `pending`.
abstract interface class RecordingPurchases {
  /// Subscribes to, or switches the recording subscription to, [productId].
  Future<Result<RecordingPurchase>> switchTo(String productId);

  /// The store's subscription settings.
  Future<void> manage();
}

/// Succeeds at once (demo mode, tests, and builds before the store work is
/// merged). [onSwitched] tells a fake cloud the tier was bought.
class FakeRecordingPurchases implements RecordingPurchases {
  FakeRecordingPurchases({this.onSwitched, this.completes = true});

  final void Function(String productId)? onSwitched;

  /// False: the person cancels the store's sheet.
  bool completes;

  /// Every product asked for, in order (tests).
  final List<String> asked = [];
  int managed = 0;

  @override
  Future<Result<RecordingPurchase>> switchTo(String productId) async {
    asked.add(productId);
    if (completes) onSwitched?.call(productId);
    return Ok(RecordingPurchase(productId: productId, completed: completes));
  }

  @override
  Future<void> manage() async => managed++;
}
