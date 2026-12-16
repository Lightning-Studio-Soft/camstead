import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/screens/lock_setup_screen.dart';
import 'package:camstead/features/lock/presentation/widgets/biometric_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Once, after Camstead is set up: offer to lock it with a PIN, and Face ID
/// or a fingerprint when the phone has one. The caller skips demo mode.
/// Asked or not, it isn't asked again (Settings → App lock has it).
Future<void> offerLockOnce(BuildContext context) async {
  final g = GetIt.I;
  if (!g.isRegistered<AppLockCubit>() || !g.isRegistered<LocalPrefs>()) {
    return;
  }
  final prefs = g<LocalPrefs>();
  final lock = g<AppLockCubit>();
  if (prefs.getBool(LocalPrefs.kLockOffered) ?? false) return;
  await prefs.setBool(LocalPrefs.kLockOffered, value: true);
  if (lock.state.enabled) return;
  await lock.refreshBiometrics();
  if (!context.mounted) return;
  final yes = await showCsSheet<bool>(
    context,
    title: context.l10n.lockOfferTitle,
    scrollable: true,
    builder: (ctx) => LockOfferBody(
      biometrics: lock.state.biometrics,
      onAnswer: (v) => Navigator.of(ctx).pop(v),
    ),
  );
  if (yes != true || !context.mounted) return;
  final set = await context.push<bool>(
    LockPaths.setup,
    extra: const LockSetupArgs(),
  );
  // A PIN first; then Face ID (it asks once to switch it on).
  if ((set ?? false) && lock.state.biometrics != null) {
    await lock.setBiometrics(on: true);
  }
}

/// The offer: what locking does, Turn on or Not now.
class LockOfferBody extends StatelessWidget {
  const LockOfferBody({
    required this.biometrics,
    required this.onAnswer,
    super.key,
  });

  /// What the phone has (Face ID, a fingerprint…), if anything.
  final BiometricKind? biometrics;
  final ValueChanged<bool> onAnswer;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final kind = biometrics;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Icon(
          kind == null ? CsIconsFill.lockKey : biometricIcon(kind),
          size: 44,
          color: t.colors.primary,
        ),
        const SizedBox(height: CsSpace.s12),
        Text(
          kind == null
              ? l.lockOfferHelper
              : l.lockOfferHelperBiometric(biometricLabel(l, kind)),
          textAlign: TextAlign.center,
          style: t.text.body,
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('lockOffer.on'),
          label: l.lockOfferOn,
          onPressed: () => onAnswer(true),
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.ghost(
          key: const Key('lockOffer.later'),
          label: l.lockOfferLater,
          expand: true,
          size: CsButtonSize.large,
          onPressed: () => onAnswer(false),
        ),
        const SizedBox(height: CsSpace.s8),
        Text(
          l.lockOfferSettings,
          textAlign: TextAlign.center,
          style: t.text.caption.copyWith(color: t.colors.inkMuted),
        ),
      ],
    );
  }
}
