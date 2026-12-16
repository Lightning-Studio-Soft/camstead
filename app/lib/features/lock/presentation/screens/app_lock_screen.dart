import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/screens/lock_setup_screen.dart';
import 'package:camstead/features/lock/presentation/widgets/biometric_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Settings → App lock: on/off, PIN or pattern, biometrics, when it locks,
/// and what the app switcher and lock screen show.
class AppLockScreen extends StatefulWidget {
  const AppLockScreen({super.key});

  @override
  State<AppLockScreen> createState() => _AppLockScreenState();
}

class _AppLockScreenState extends State<AppLockScreen> {
  @override
  void initState() {
    super.initState();
    unawaited(context.read<AppLockCubit>().refreshBiometrics());
  }

  AppLockCubit get _lock => context.read<AppLockCubit>();

  Future<bool> _verify() async =>
      await context.push<bool>(LockPaths.verify) ?? false;

  Future<void> _setup(LockMethod method, {required bool change}) =>
      context.push<bool>(
        LockPaths.setup,
        extra: LockSetupArgs(method: method, change: change),
      );

  Future<void> _toggle({required bool on}) async {
    if (on) {
      await _setup(LockMethod.pin, change: false);
    } else if (await _verify()) {
      await _lock.disable();
    }
  }

  Future<void> _change(LockMethod method) async {
    if (await _verify() && mounted) await _setup(method, change: true);
  }

  Future<void> _pickLockAfter(LockAfter current) async {
    final l = context.l10n;
    final picked = await showCsSheet<LockAfter>(
      context,
      title: l.lockAfter,
      builder: (ctx) => CsGroup(
        children: [
          for (final a in LockAfter.values)
            CsRow(
              key: Key('lock.after.${a.name}'),
              title: lockAfterLabel(l, a),
              showChevron: false,
              trailing: a == current
                  ? Icon(
                      CsIconsBold.check,
                      size: CsSpace.s20,
                      color: ctx.cs.colors.primary,
                    )
                  : null,
              onTap: () => Navigator.of(ctx).pop(a),
            ),
        ],
      ),
    );
    if (picked != null) await _lock.setLockAfter(picked);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<AppLockCubit, AppLockState>(
      builder: (context, s) {
        final method = s.method ?? LockMethod.pin;
        final kind = s.biometrics;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.lockTitle)),
          body: ListView(
            key: const Key('lock.list'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                CsSpace.s40,
              ),
            ),
            children: [
              CsGroup(
                children: [
                  CsSwitchRow(
                    key: const Key('lock.enabled'),
                    icon: CsIconsFill.lockKey,
                    title: l.lockTitle,
                    value: s.enabled,
                    onChanged: (on) => unawaited(_toggle(on: on)),
                  ),
                ],
              ),
              if (!s.enabled) CsFootnote(l.lockOffFootnote),
              if (s.enabled) ...[
                CsSectionHeader(title: l.lockUnlockSection),
                CsGroup(
                  children: [
                    if (patternAvailable)
                      CsRow(
                        key: const Key('lock.method'),
                        icon: CsIconsFill.dotsNine,
                        title: l.lockMethod,
                        value: lockMethodLabel(l, method),
                        onTap: () => unawaited(
                          _change(
                            method == LockMethod.pin
                                ? LockMethod.pattern
                                : LockMethod.pin,
                          ),
                        ),
                      ),
                    CsRow(
                      key: const Key('lock.change'),
                      icon: CsIconsFill.password,
                      title: method == LockMethod.pin
                          ? l.lockChangePin
                          : l.lockChangePattern,
                      onTap: () => unawaited(_change(method)),
                    ),
                    if (kind != null)
                      CsSwitchRow(
                        key: const Key('lock.useBiometrics'),
                        icon: biometricIcon(kind),
                        title: biometricLabel(l, kind),
                        value: s.settings.biometrics,
                        onChanged: s.authenticating
                            ? null
                            : (on) => unawaited(_lock.setBiometrics(on: on)),
                      ),
                    CsRow(
                      key: const Key('lock.after'),
                      icon: CsIconsFill.timer,
                      title: l.lockAfter,
                      value: lockAfterLabel(l, s.settings.lockAfter),
                      onTap: () =>
                          unawaited(_pickLockAfter(s.settings.lockAfter)),
                    ),
                  ],
                ),
                CsFootnote(l.lockForgotFootnote),
              ],
              CsSectionHeader(title: l.lockPrivacySection),
              CsGroup(
                children: [
                  // A computer's window list isn't a phone's app switcher.
                  if (PlatformCaps.current.mobile)
                    CsSwitchRow(
                      key: const Key('lock.hideInSwitcher'),
                      icon: CsIconsFill.eyeSlash,
                      title: l.lockHideInSwitcher,
                      value: s.settings.hideInSwitcher,
                      onChanged: (on) =>
                          unawaited(_lock.setHideInSwitcher(on: on)),
                    ),
                  CsSwitchRow(
                    key: const Key('lock.hidePictures'),
                    icon: CsIconsFill.imageSquare,
                    title: l.lockHidePictures,
                    value: s.settings.hidePictures,
                    onChanged: (on) => unawaited(_lock.setHidePictures(on: on)),
                  ),
                ],
              ),
              // FLAG_SECURE hides the app from recents and screenshots alike.
              if (PlatformCaps.current.isAndroid)
                CsFootnote(l.lockSecureFootnote),
            ],
          ),
        );
      },
    );
  }
}
