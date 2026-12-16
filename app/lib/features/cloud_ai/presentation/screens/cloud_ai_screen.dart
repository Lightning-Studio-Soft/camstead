import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_routes.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/widgets/ai_day.dart';
import 'package:camstead/features/cloud_ai/presentation/widgets/cloud_ai_consent.dart';
import 'package:camstead/features/detection/presentation/widgets/busy_camera_row.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/features/plans/plans_routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class CloudAiScreen extends StatelessWidget {
  const CloudAiScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider<CloudAiCubit>(
      create: (_) {
        final cubit = GetIt.I<CloudAiCubit>(param1: hub, param2: true);
        unawaited(cubit.load());
        return cubit;
      },
      child: HubLinkScope(
        hub: hub,
        child: CloudAiView(hub: hub),
      ),
    ),
  );
}

/// Settings → Cloud AI (ADR 0116): the home's switch with its one-line
/// privacy note and today's use; without the plan, what Cloud AI adds over
/// the hub's free local AI.
class CloudAiView extends StatefulWidget {
  const CloudAiView({this.hub, super.key});

  /// Whose busy camera gets its quiet row (ADR 0123).
  final HubRepository? hub;

  @override
  State<CloudAiView> createState() => _CloudAiViewState();
}

class _CloudAiViewState extends State<CloudAiView> {
  /// Linked for this switch already: refused again, it says so instead of
  /// asking in circles.
  bool _linked = false;

  /// The hub isn't the account's: the link, then on (consent was given).
  Future<void> _link(BuildContext context, CloudAiCubit cubit) async {
    if (_linked || context.read<HubLinkCubit?>() == null) {
      CsToast.show(
        context,
        context.l10n.cloudRecordingNotOwner,
        kind: CsToastKind.error,
      );
      return;
    }
    if (!await ensureHubLinked(context) || cubit.isClosed) return;
    _linked = true;
    await cubit.confirmEnable();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<CloudAiCubit>();
    return BlocConsumer<CloudAiCubit, CloudAiState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        CloudAiEffect.planRequired => CsToast.show(
          context,
          l.cloudAiPlanRequired,
          kind: CsToastKind.warning,
          actionLabel: l.cloudAiSeePlans,
          actionKey: const Key('cloudAi.planRequired.plans'),
          onAction: () => unawaited(context.push(PlansPaths.plus)),
        ),
        CloudAiEffect.notLinked => unawaited(_link(context, cubit)),
        CloudAiEffect.failed => showFailure(context, s.effectFailure),
        CloudAiEffect.askConsent => unawaited(_askConsent(context, cubit)),
        null => null,
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.cloudAiTitle)),
        body: RefreshIndicator(
          onRefresh: cubit.refresh,
          child: ListView(
            key: const Key('cloudAi.list'),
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
              if (s.loading)
                CsSkeleton(height: 220, radius: t.radii.cardBr)
              else if (s.signedOut)
                CsEmptyState(
                  icon: CsIconsFill.sparkle,
                  title: l.cloudAiSignInTitle,
                  helper: l.cloudAiSignInHelper,
                  actionLabel: l.accountSignIn,
                  actionKey: const Key('cloudAi.signIn'),
                  onAction: () => unawaited(_signIn(context, cubit)),
                )
              else if (s.notOffered)
                CsEmptyState(
                  key: const Key('cloudAi.notAvailable'),
                  icon: CsIconsFill.sparkle,
                  title: l.cloudAiNotAvailable,
                )
              else if (s.unavailable)
                CsEmptyState(
                  key: const Key('cloudAi.offline'),
                  icon: CsIconsFill.cloudSlash,
                  title: l.cloudAiOfflineTitle,
                  helper: l.cloudAiOfflineHelper,
                  actionLabel: l.commonRetry,
                  actionKey: const Key('cloudAi.retry'),
                  onAction: () => unawaited(cubit.refresh()),
                )
              else if (!s.entitled)
                const CsEntrance(child: CloudAiUpsell())
              else ...[
                if (s.owner)
                  HubLinkCard(onLinked: () => unawaited(cubit.refresh())),
                CsEntrance(
                  child: CsGroup(
                    children: [
                      CsSwitchRow(
                        key: const Key('cloudAi.switch'),
                        icon: CsIconsFill.sparkle,
                        title: l.cloudAiDescribe,
                        subtitle: !s.owner
                            ? l.cloudAiOwnerOnly
                            : s.pausedOnHub
                            ? l.cloudAiPausedOnHub
                            : null,
                        value: s.enabled,
                        onChanged: s.owner && !s.busy
                            ? (v) => unawaited(_switch(cubit, on: v))
                            : null,
                      ),
                      // Where Ask is, once it can answer.
                      if (s.active)
                        CsRow(
                          key: const Key('cloudAi.ask'),
                          icon: CsIconsFill.chatCircleText,
                          title: l.cloudAiAskTitle,
                          onTap: () => unawaited(
                            context.push(
                              CloudAiPaths.ask,
                              extra: s.status?.usage?.questionsLeft,
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
                // What turning it on means for the pictures (ADR 0116 §3).
                const SizedBox(height: CsSpace.s8),
                CsFootnote(
                  l.cloudAiPrivacyNote,
                  key: const Key('cloudAi.privacy'),
                ),
                if (s.status?.usage case final u?) ...[
                  const SizedBox(height: CsSpace.s16),
                  CsEntrance(index: 1, child: AiDay(usage: u)),
                ],
                if (widget.hub case final hub?) ...[
                  const SizedBox(height: CsSpace.s16),
                  BusyCameraRow(hub: hub),
                ],
              ],
            ],
          ),
        ),
      ),
    );
  }

  Future<void> _switch(CloudAiCubit cubit, {required bool on}) {
    _linked = false;
    return cubit.setEnabled(on: on);
  }

  /// Back from signing in, the plan is read again.
  Future<void> _signIn(BuildContext context, CloudAiCubit cubit) async {
    await context.push(AccountPaths.account);
    if (!context.mounted) return;
    unawaited(context.read<HubLinkCubit?>()?.check());
    await cubit.refresh();
  }

  /// Turning AI on: the sheet that names Anthropic first; only Turn on
  /// sends anything.
  Future<void> _askConsent(BuildContext context, CloudAiCubit cubit) async {
    final ok = await showCloudAiConsent(context);
    if (ok && !cubit.isClosed) await cubit.confirmEnable();
  }
}

/// What Cloud AI adds over the free local AI, and the way to the plans.
class CloudAiUpsell extends StatelessWidget {
  const CloudAiUpsell({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    Widget line(IconData icon, String text) => Padding(
      padding: const EdgeInsets.only(top: CsSpace.s12),
      child: Row(
        children: [
          Icon(icon, size: 20, color: t.colors.primary),
          const SizedBox(width: CsSpace.s12),
          Expanded(child: Text(text, style: t.text.body)),
        ],
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsCard(
          key: const Key('cloudAi.upsell'),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(l.cloudAiUpsellTitle, style: t.text.title),
              line(CsIconsFill.sparkle, l.cloudAiAddsDescriptions),
              line(CsIconsFill.calendarCheck, l.cloudAiAddsSummary),
              line(CsIconsFill.chatCircleText, l.cloudAiAddsAsk),
              const SizedBox(height: CsSpace.s16),
              CsButton(
                key: const Key('cloudAi.seePlans'),
                label: l.cloudAiSeePlans,
                onPressed: () => unawaited(context.push(PlansPaths.plus)),
              ),
            ],
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        CsFootnote(l.cloudAiLocalNote),
      ],
    );
  }
}
