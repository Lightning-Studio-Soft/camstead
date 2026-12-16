import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/widgets/biometric_labels.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_entry.dart';
import 'package:camstead/features/lock/presentation/widgets/pin_pad.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// The stored PIN or pattern, checked by [AppLockCubit]: a wrong one
/// shakes and says so, five in a row show the wait (counting down), and on
/// the lock screen the biometrics key sits in the pad's corner.
class LockCheck extends StatefulWidget {
  const LockCheck({
    required this.unlock,
    this.onVerified,
    this.footer,
    super.key,
  });

  /// The lock screen (a right entry unlocks the app), or settings asking
  /// for the current one ([onVerified]).
  final bool unlock;
  final VoidCallback? onVerified;
  final Widget? footer;

  @override
  State<LockCheck> createState() => _LockCheckState();
}

class _LockCheckState extends State<LockCheck> {
  int _errorId = 0;
  bool _wrong = false;
  Timer? _tick;

  @override
  void initState() {
    super.initState();
    _countDown(context.read<AppLockCubit>());
  }

  /// Redraws every second while waiting after too many wrong attempts.
  void _countDown(AppLockCubit cubit) {
    if (_tick != null || !cubit.state.attempts.waiting(cubit.now())) return;
    _tick = Timer.periodic(const Duration(seconds: 1), (_) {
      if (!mounted) return;
      if (!cubit.state.attempts.waiting(cubit.now())) {
        _tick?.cancel();
        _tick = null;
      }
      setState(() {});
    });
  }

  @override
  void dispose() {
    _tick?.cancel();
    super.dispose();
  }

  Future<void> _submit(AppLockCubit cubit, String secret) async {
    final ok = widget.unlock
        ? await cubit.submit(secret)
        : await cubit.verify(secret);
    if (ok && mounted) widget.onVerified?.call();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<AppLockCubit>();
    return BlocConsumer<AppLockCubit, AppLockState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        if (s.effect != LockEffect.wrong) return;
        CsHaptics.medium();
        setState(() {
          _errorId++;
          _wrong = true;
        });
        _countDown(cubit);
      },
      builder: (context, s) {
        final method = s.method ?? LockMethod.pin;
        final pin = method == LockMethod.pin;
        final left = s.attempts.remaining(cubit.now());
        final waiting = left > Duration.zero;
        final title = widget.unlock
            ? (pin ? l.lockEnterPin : l.lockDrawPattern)
            : (pin ? l.lockEnterCurrentPin : l.lockDrawCurrentPattern);
        final message = waiting
            ? l.lockTryAgainIn(formatWait(left))
            : _wrong
            ? (pin ? l.lockWrongPin : l.lockWrongPattern)
            : null;
        final kind = s.biometrics;
        return LockEntry(
          key: ValueKey(method),
          method: method,
          title: title,
          length: s.length,
          message: message,
          error: message != null,
          enabled: !waiting && !s.checking && !s.authenticating,
          errorId: _errorId,
          onEdit: () {
            if (_wrong) setState(() => _wrong = false);
          },
          onSubmit: (v) => unawaited(_submit(cubit, v)),
          biometricKey: widget.unlock && s.canUseBiometrics && kind != null
              ? BiometricKey(
                  icon: biometricIcon(kind),
                  label: biometricLabel(l, kind),
                  enabled: !s.authenticating,
                  onTap: () => unawaited(cubit.unlockWithBiometrics()),
                )
              : null,
          footer: widget.footer,
        );
      },
    );
  }
}
