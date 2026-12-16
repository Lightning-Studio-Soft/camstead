import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/cubit/lock_setup_cubit.dart';
import 'package:camstead/features/lock/presentation/widgets/biometric_labels.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_entry.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// What the setup screen is for: turning the lock on, or a new PIN or
/// pattern ([change], after the current one was entered).
class LockSetupArgs {
  const LockSetupArgs({this.method = LockMethod.pin, this.change = false});
  final LockMethod method;
  final bool change;
}

/// Choose a PIN (or a pattern on Android), then enter it again. Pops true
/// once saved.
class LockSetupScreen extends StatelessWidget {
  const LockSetupScreen({this.args = const LockSetupArgs(), super.key});
  final LockSetupArgs args;

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (context) {
      final lock = context.read<AppLockCubit>();
      return LockSetupCubit(
        method: patternAvailable ? args.method : LockMethod.pin,
        save: args.change ? lock.change : lock.enable,
      );
    },
    child: const LockSetupView(),
  );
}

class LockSetupView extends StatelessWidget {
  const LockSetupView({this.initialPattern = const [], super.key});

  /// A pattern to show from the start (previews).
  final List<int> initialPattern;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocConsumer<LockSetupCubit, LockSetupState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case LockSetupEffect.saved:
            CsHaptics.light();
            context.pop(true);
          case LockSetupEffect.refused:
            context.pop(false);
          case LockSetupEffect.mismatch || LockSetupEffect.invalid:
            CsHaptics.medium();
          case null:
            break;
        }
      },
      builder: (context, s) {
        final cubit = context.read<LockSetupCubit>();
        final pin = s.method == LockMethod.pin;
        final confirm = s.step == LockSetupStep.confirm;
        final title = pin
            ? (confirm ? l.lockConfirmPin : l.lockChoosePin)
            : (confirm ? l.lockConfirmPattern : l.lockChoosePattern);
        final problem =
            s.effect == LockSetupEffect.mismatch ||
            s.effect == LockSetupEffect.invalid;
        final message = s.effect == LockSetupEffect.mismatch
            ? l.lockMismatch
            : (pin ? l.lockPinHint : l.lockPatternHint);
        return Scaffold(
          appBar: CsAppBar(title: Text(l.lockTitle)),
          body: SafeArea(
            top: false,
            child: CsMaxWidth(
              maxWidth: CsLayout.maxFocused,
              child: Padding(
                padding: const EdgeInsets.fromLTRB(
                  CsSpace.screen,
                  CsSpace.s8,
                  CsSpace.screen,
                  CsSpace.s24,
                ),
                child: LockEntry(
                  key: ValueKey('${s.method.name}.${s.step.name}'),
                  method: s.method,
                  title: title,
                  message: message,
                  error: problem,
                  length: confirm && pin ? s.first?.length : null,
                  enabled: !s.saving,
                  errorId: s.effectId,
                  initialPattern: initialPattern,
                  onSubmit: (v) => unawaited(cubit.enter(v)),
                  top: patternAvailable && !confirm
                      ? CsSegmented<LockMethod>(
                          key: const Key('lock.setupMethod'),
                          segments: [
                            for (final m in LockMethod.values)
                              CsSegment(
                                value: m,
                                label: lockMethodLabel(l, m),
                                key: Key('lock.setupMethod.${m.name}'),
                              ),
                          ],
                          selected: s.method,
                          onChanged: cubit.setMethod,
                        )
                      : null,
                ),
              ),
            ),
          ),
        );
      },
    );
  }
}
