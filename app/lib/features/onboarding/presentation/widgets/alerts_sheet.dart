import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/onboarding/presentation/cubit/alerts_setup_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// The phone's alert permission: the app's own, else the platform's.
AlertPermission alertPermission() => GetIt.I.isRegistered<AlertPermission>()
    ? GetIt.I<AlertPermission>()
    : PlatformAlertPermission();

/// "Know when someone comes": says why, then asks the phone, switches to
/// Away and sends a test alert (2026-12-04). From the setup guide,
/// the home's status line and Settings → Alerts.
Future<void> showAlertsSheet(
  BuildContext context, {
  required HubRepository hub,
  HubMode? mode,
}) => showCsSheet<void>(
  context,
  scrollable: true,
  builder: (_) => BlocProvider(
    create: (_) {
      final cubit = GetIt.I<AlertsSetupCubit>(param1: hub);
      unawaited(cubit.load(mode: mode));
      return cubit;
    },
    child: const AlertsSheet(),
  ),
);

class AlertsSheet extends StatefulWidget {
  const AlertsSheet({super.key});

  @override
  State<AlertsSheet> createState() => _AlertsSheetState();
}

class _AlertsSheetState extends State<AlertsSheet> {
  late final AppLifecycleListener _life;

  @override
  void initState() {
    super.initState();
    // Back from the phone's settings: allowed now?
    _life = AppLifecycleListener(
      onResume: () => unawaited(context.read<AlertsSetupCubit>().recheck()),
    );
  }

  @override
  void dispose() {
    _life.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AlertsSetupCubit>();
    final computer = PlatformCaps.current.desktop;
    return BlocConsumer<AlertsSetupCubit, AlertsSetupState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        AlertsEffect.testSent => CsToast.show(
          context,
          l.onboardingTestSent,
          kind: CsToastKind.success,
        ),
        AlertsEffect.testNotSent => CsToast.show(
          context,
          l.onboardingTestNotSent,
          kind: CsToastKind.warning,
        ),
        AlertsEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) {
        final (icon, title, helper) = switch (s.stage) {
          AlertsStage.blocked => (
            CsIcons.bellSlash,
            l.onboardingAlertsBlockedTitle,
            l.onboardingAlertsBlockedHelper,
          ),
          AlertsStage.on when s.noCloud => (
            CsIconsFill.cloudSlash,
            l.onboardingAlertsCloudTitle,
            l.onboardingAlertsCloudHelper,
          ),
          AlertsStage.on => (
            CsIconsFill.checkCircle,
            l.onboardingAlertsOnTitle,
            computer
                ? l.onboardingAlertsOnComputer
                : l.onboardingAlertsOnHelper,
          ),
          _ => (
            CsIconsFill.bellRinging,
            l.onboardingAlertsTitle,
            computer
                ? l.onboardingAlertsHelperComputer
                : l.onboardingAlertsHelper,
          ),
        };
        return Column(
          key: const Key('alerts.sheet'),
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const SizedBox(height: CsSpace.s8),
            Center(
              child: ExcludeSemantics(
                child: AnimatedSwitcher(
                  duration: CsMotion.of(context, CsMotion.base),
                  child: Container(
                    key: ValueKey(icon),
                    width: 72,
                    height: 72,
                    decoration: BoxDecoration(
                      color: s.stage == AlertsStage.blocked
                          ? t.colors.surface
                          : t.colors.primaryContainer,
                      shape: BoxShape.circle,
                    ),
                    child: Icon(
                      icon,
                      size: 36,
                      color: s.stage == AlertsStage.blocked
                          ? t.colors.inkMuted
                          : t.colors.onPrimaryContainer,
                    ),
                  ),
                ),
              ),
            ),
            const SizedBox(height: CsSpace.s16),
            Semantics(
              header: true,
              child: Text(
                title,
                key: Key(
                  s.noCloud ? 'alerts.noCloud' : 'alerts.${s.stage.name}',
                ),
                style: t.text.title,
                textAlign: TextAlign.center,
              ),
            ),
            const SizedBox(height: CsSpace.s6),
            Text(
              helper,
              style: t.text.body.copyWith(color: t.colors.inkMuted),
              textAlign: TextAlign.center,
            ),
            const SizedBox(height: CsSpace.s20),
            if ((s.stage == AlertsStage.explain ||
                    s.stage == AlertsStage.asking) &&
                (s.turnsAway || !computer)) ...[
              CsGroup(
                children: [
                  if (s.turnsAway)
                    CsRow(
                      icon: CsIconsFill.shieldCheck,
                      title: l.onboardingAlertsAway,
                      showChevron: false,
                    ),
                  if (!computer)
                    CsRow(
                      icon: CsIconsFill.bellRinging,
                      title: l.onboardingAlertsTest,
                      showChevron: false,
                    ),
                ],
              ),
              const SizedBox(height: CsSpace.s20),
            ],
            ..._buttons(context, s, cubit),
          ],
        );
      },
    );
  }

  List<Widget> _buttons(
    BuildContext context,
    AlertsSetupState s,
    AlertsSetupCubit cubit,
  ) {
    final l = context.l10n;
    final close = Center(
      child: CsButton.ghost(
        key: const Key('alerts.close'),
        label: s.stage == AlertsStage.on && !s.noCloud
            ? l.commonDone
            : l.onboardingAlertsNotNow,
        onPressed: () => Navigator.of(context).pop(),
      ),
    );
    return switch (s.stage) {
      AlertsStage.loading => [const CsSkeleton(height: 52)],
      AlertsStage.explain || AlertsStage.asking => [
        CsButton(
          key: const Key('alerts.turnOn'),
          label: l.onboardingAlertsTurnOn,
          loading: s.stage == AlertsStage.asking,
          onPressed: s.stage == AlertsStage.asking
              ? null
              : () => unawaited(cubit.turnOn()),
        ),
        const SizedBox(height: CsSpace.s8),
        close,
      ],
      AlertsStage.blocked => [
        CsButton(
          key: const Key('alerts.openSettings'),
          label: l.onboardingAlertsOpenSettings,
          onPressed: () => unawaited(cubit.openSettings()),
        ),
        const SizedBox(height: CsSpace.s8),
        close,
      ],
      AlertsStage.on when PlatformCaps.current.desktop => [close],
      // No cloud: Away from home first (the owner's or an admin's).
      AlertsStage.on when s.noCloud => [
        CsButton(
          key: const Key('alerts.turnOnCloud'),
          label: l.onboardingAlertsTurnOn,
          onPressed: () {
            if (!cubit.manages) {
              CsToast.show(context, l.onboardingAwayOwnerOnly);
              return;
            }
            final router = GoRouter.of(context);
            Navigator.of(context).pop();
            unawaited(router.push(AppRoutes.awaySetup));
          },
        ),
        const SizedBox(height: CsSpace.s8),
        close,
      ],
      AlertsStage.on => [
        CsButton(
          key: const Key('alerts.sendTest'),
          label: l.onboardingSendTest,
          icon: CsIconsFill.bellRinging,
          loading: s.sending,
          onPressed: s.sending ? null : () => unawaited(cubit.sendTest()),
        ),
        const SizedBox(height: CsSpace.s8),
        close,
      ],
    };
  }
}
