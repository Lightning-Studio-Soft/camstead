import 'package:flutter/widgets.dart';

/// Plus features the homes screens show (contracts/plans.md `features`).
enum PlusFeature { hubBackup, settingsSync, alertHistory }

/// The one seam between the homes screens and the account's plan.
///
/// The hub and the cloud decide: screens pass what they were told, as
/// `refused` (`plan_required`, a history that isn't kept) or `confirmed`
/// (a backup went up, history is kept). Until they've said either, the
/// app's own entitlements ([entitled], from the plans feature) tell
/// whether the signed-in account's plan includes the feature. [open] shows
/// where to get Plus (Settings → Plus).
class PlusGate {
  const PlusGate({this.entitled, this.open});

  /// Whether the signed-in account's plan includes [PlusFeature] now; null
  /// when the app doesn't know (signed out, not loaded yet).
  final bool? Function(PlusFeature feature)? entitled;

  /// Shows where to get Plus; null: nowhere in this build.
  final void Function(BuildContext context)? open;

  /// "Needs Plus": the hub or cloud refused; or, while they haven't
  /// confirmed it works, the app knows the plan doesn't include [feature].
  /// A hub owned by another account is the hub's word, never this phone's
  /// plan.
  bool needsPlus(
    PlusFeature feature, {
    required bool refused,
    bool confirmed = false,
  }) => refused || (!confirmed && entitled?.call(feature) == false);
}
