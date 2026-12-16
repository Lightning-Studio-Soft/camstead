import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/onboarding/domain/setup_guide.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// "Finish setting up" on Cameras home (2026-12-04): three steps,
/// each ticked from the real state, a progress ring, and a menu to hide it.
/// No tips, no celebration: once every step is done it goes, unless Settings
/// opened it: then it stays, ticked, until Close. Opened from there it comes
/// into view. A ticked step still opens its place.
class SetupGuideCard extends StatefulWidget {
  const SetupGuideCard({required this.manages, this.onChanged, super.key});

  /// Owners and admins set away access up; others are told who does.
  final bool manages;

  /// After a step's page or sheet closes: the home's state may have moved.
  final VoidCallback? onChanged;

  @override
  State<SetupGuideCard> createState() => _SetupGuideCardState();
}

class _SetupGuideCardState extends State<SetupGuideCard> {
  /// Opened from Settings: bring it into view once it shows.
  var _reveal = false;

  @override
  void initState() {
    super.initState();
    SetupGuideCubit.reopened.addListener(_onReopened);
  }

  @override
  void dispose() {
    SetupGuideCubit.reopened.removeListener(_onReopened);
    super.dispose();
  }

  void _onReopened() => setState(() => _reveal = true);

  void _bringIntoView() {
    if (!mounted || Scrollable.maybeOf(context) == null) return;
    Scrollable.ensureVisible(
      context,
      // Clear of the status bar the list runs under.
      alignment: 0.15,
      duration: CsMotion.of(context, CsMotion.slow),
      curve: CsMotion.baseCurve,
    );
  }

  @override
  Widget build(BuildContext context) {
    final s = context.watch<SetupGuideCubit>().state;
    if (_reveal && s.visible) {
      _reveal = false;
      WidgetsBinding.instance.addPostFrameCallback((_) => _bringIntoView());
    }
    return AnimatedSize(
      duration: CsMotion.of(context, CsMotion.base),
      curve: CsMotion.baseCurve,
      child: s.visible
          ? Padding(
              padding: const EdgeInsets.only(bottom: CsSpace.s12),
              child: _Card(
                state: s,
                manages: widget.manages,
                onChanged: widget.onChanged,
              ),
            )
          : const SizedBox(width: double.infinity),
    );
  }
}

class _Card extends StatelessWidget {
  const _Card({required this.state, required this.manages, this.onChanged});

  final SetupGuideState state;
  final bool manages;
  final VoidCallback? onChanged;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final total = state.steps.length;
    final done = state.doneCount;
    return CsCard(
      key: const Key('guide.card'),
      padding: const EdgeInsets.fromLTRB(
        CsSpace.s16,
        CsSpace.s12,
        CsSpace.s4,
        CsSpace.s8,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              _Ring(done: done, total: total),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Semantics(
                      header: true,
                      child: Text(
                        state.allDone
                            ? l.onboardingGuideDone
                            : l.onboardingGuideTitle,
                        style: t.text.headline,
                      ),
                    ),
                    Text(
                      l.onboardingGuideProgress(done, total),
                      key: const Key('guide.progress'),
                      style: t.text.caption.copyWith(color: t.colors.inkMuted),
                    ),
                  ],
                ),
              ),
              if (state.allDone)
                IconButton(
                  key: const Key('guide.close'),
                  tooltip: l.commonClose,
                  icon: Icon(CsIconsBold.x, color: t.colors.inkMuted),
                  onPressed: () =>
                      unawaited(context.read<SetupGuideCubit>().finish()),
                )
              else
                IconButton(
                  key: const Key('guide.menu'),
                  tooltip: l.onboardingMore,
                  icon: Icon(CsIconsBold.dotsThree, color: t.colors.inkMuted),
                  onPressed: () => unawaited(_menu(context)),
                ),
            ],
          ),
          const SizedBox(height: CsSpace.s4),
          for (final step in state.steps)
            _StepRow(
              step: step,
              done: state.facts.done(step),
              next: step == state.next,
              // Away from home is the owner's to change: nothing to open once
              // it's on.
              onTap:
                  step == GuideStep.away && !manages && state.facts.done(step)
                  ? null
                  : () => unawaited(_open(context, step)),
            ),
        ],
      ),
    );
  }

  Future<void> _menu(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<SetupGuideCubit>();
    await showCsSheet<void>(
      context,
      builder: (ctx) => CsGroup(
        children: [
          CsRow(
            key: const Key('guide.hide'),
            icon: CsIconsFill.clockCountdown,
            title: l.onboardingHideForNow,
            showChevron: false,
            onTap: () {
              Navigator.of(ctx).pop();
              unawaited(cubit.hideForNow());
            },
          ),
          CsRow(
            key: const Key('guide.dismiss'),
            icon: CsIconsFill.eyeSlash,
            title: l.onboardingDontShow,
            showChevron: false,
            onTap: () {
              Navigator.of(ctx).pop();
              unawaited(cubit.dontShowAgain());
            },
          ),
        ],
      ),
    );
  }

  Future<void> _open(BuildContext context, GuideStep step) async {
    final cubit = context.read<SetupGuideCubit>();
    final done = cubit.state.facts.done(step);
    switch (step) {
      case GuideStep.camera:
        await context.push(AppRoutes.addCamera);
      // On: what this phone hears about.
      case GuideStep.alerts when done:
        await context.push(AlertsPaths.alerts);
        if (!cubit.isClosed) await cubit.refreshAccess();
      case GuideStep.alerts:
        await showAlertsSheet(
          context,
          hub: cubit.hub,
          mode: cubit.state.facts.away ? HubMode.away : null,
        );
        if (!cubit.isClosed) await cubit.refreshAccess();
      case GuideStep.away:
        if (!manages) {
          CsToast.show(context, context.l10n.onboardingAwayOwnerOnly);
          return;
        }
        await context.push(AppRoutes.awaySetup);
      case GuideStep.hubOn when done:
        await context.push(SettingsPaths.hub);
      case GuideStep.hubOn:
        await showNeedsHub(context, HubOnly.awayViewing);
      case GuideStep.phoneAlerts:
        await context.push(SettingsPaths.pairPhone);
        if (!cubit.isClosed) await cubit.refreshPhones();
    }
    onChanged?.call();
  }
}

/// How far along: a ring that fills a third per step.
class _Ring extends StatelessWidget {
  const _Ring({required this.done, required this.total});
  final int done;
  final int total;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    return ExcludeSemantics(
      child: SizedBox.square(
        dimension: 36,
        child: TweenAnimationBuilder<double>(
          tween: Tween(end: total == 0 ? 0 : done / total),
          duration: CsMotion.of(context, CsMotion.slow),
          curve: CsMotion.baseCurve,
          builder: (context, v, _) => CircularProgressIndicator(
            value: v,
            strokeWidth: 4,
            strokeCap: StrokeCap.round,
            color: c.primary,
            backgroundColor: c.primaryContainer,
          ),
        ),
      ),
    );
  }
}

class _StepRow extends StatelessWidget {
  const _StepRow({
    required this.step,
    required this.done,
    required this.next,
    required this.onTap,
  });

  final GuideStep step;
  final bool done;
  final bool next;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final (title, helper) = switch (step) {
      GuideStep.camera => (l.onboardingStepCamera, null),
      GuideStep.alerts => (l.onboardingStepAlerts, null),
      GuideStep.away => (l.onboardingStepAway, null),
      GuideStep.hubOn => (l.onboardingStepHubOn, l.onboardingStepHubOnHelper),
      GuideStep.phoneAlerts => (l.onboardingStepPhoneAlerts, null),
    };
    return Padding(
      padding: const EdgeInsets.only(right: CsSpace.s12, top: CsSpace.s4),
      child: Semantics(
        button: onTap != null,
        checked: done,
        label: title,
        child: ExcludeSemantics(
          child: CsPressable(
            key: Key('guide.step.${step.name}'),
            onTap: onTap,
            pressedScale: 0.98,
            child: AnimatedContainer(
              duration: CsMotion.of(context, CsMotion.base),
              padding: const EdgeInsets.symmetric(
                horizontal: CsSpace.s8,
                vertical: CsSpace.s8,
              ),
              decoration: BoxDecoration(
                color: next ? c.primaryContainer : null,
                borderRadius: t.radii.cardBr,
              ),
              child: Row(
                children: [
                  AnimatedSwitcher(
                    duration: CsMotion.of(context, CsMotion.base),
                    child: Icon(
                      done ? CsIconsFill.checkCircle : CsIcons.circle,
                      key: ValueKey(done),
                      color: done ? c.primary : c.inkMuted,
                    ),
                  ),
                  const SizedBox(width: CsSpace.s12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          title,
                          style: t.text.label.copyWith(
                            color: done
                                ? c.inkMuted
                                : next
                                ? c.onPrimaryContainer
                                : c.ink,
                          ),
                        ),
                        if (helper != null && !done)
                          Text(
                            helper,
                            style: t.text.caption.copyWith(
                              color: next ? c.onPrimaryContainer : c.inkMuted,
                            ),
                          ),
                      ],
                    ),
                  ),
                  if (onTap != null)
                    Icon(
                      CsIconsBold.caretRight,
                      size: 16,
                      color: next ? c.onPrimaryContainer : c.inkMuted,
                    ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
