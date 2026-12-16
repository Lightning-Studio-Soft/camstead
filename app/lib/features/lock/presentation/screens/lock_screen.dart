import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_check.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Covers the whole app while it's locked (inside `AppLockGate`). Offers
/// biometrics as soon as it shows, when they're on.
class LockScreen extends StatefulWidget {
  const LockScreen({super.key});

  @override
  State<LockScreen> createState() => _LockScreenState();
}

class _LockScreenState extends State<LockScreen> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) unawaited(context.read<AppLockCubit>().promptBiometrics());
    });
  }

  static bool _phoneHasHub() =>
      GetIt.I.isRegistered<PhoneHub>() && GetIt.I<PhoneHub>().hubId != null;

  Future<void> _forgot() async {
    final l = context.l10n;
    final cubit = context.read<AppLockCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.lockForgotTitle,
      // The hub inside the app goes too (forgetForLock): its cameras with it.
      helper: !_phoneHasHub()
          ? l.lockForgotHelper
          : PlatformCaps.current.desktop
          ? l.desktopLockForgotHelper
          : l.lockForgotHelperPhone,
      confirmLabel: l.lockForgotConfirm,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('lock.forgotConfirm'),
    );
    if (ok) await cubit.forgot();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    key: const Key('lock.screen'),
    body: SafeArea(
      child: CsMaxWidth(
        maxWidth: CsLayout.maxFocused,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(
            CsSpace.screen,
            CsSpace.s8,
            CsSpace.screen,
            CsSpace.s8,
          ),
          child: LockCheck(
            unlock: true,
            footer: CsButton.ghost(
              key: const Key('lock.forgot'),
              label: context.l10n.lockForgot,
              onPressed: () => unawaited(_forgot()),
            ),
          ),
        ),
      ),
    ),
  );
}
