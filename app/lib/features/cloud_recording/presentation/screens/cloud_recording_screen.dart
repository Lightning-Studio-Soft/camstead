import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/clip_keys_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/clip_keys_section.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/cloud_recording_labels.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart'
    show bundleName;
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class CloudRecordingScreen extends StatelessWidget {
  const CloudRecordingScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => MultiBlocProvider(
      providers: [
        BlocProvider<CloudRecordingCubit>(
          create: (_) {
            final cubit = GetIt.I<CloudRecordingCubit>(param1: hub);
            unawaited(cubit.load());
            return cubit;
          },
        ),
        // Phone only: "Encrypt with your key" (ADR 0035).
        BlocProvider<ClipKeysCubit>(
          create: (_) {
            final keys = GetIt.I<ClipKeysCubit>(param1: hub);
            unawaited(keys.load());
            return keys;
          },
        ),
      ],
      child: HubLinkScope(
        hub: hub,
        child: const ClipKeysEffects(child: CloudRecordingView()),
      ),
    ),
  );
}

/// Settings → Cloud recording (owner): each camera's plan and status, the
/// account's plan, and what happens when a plan ends.
class CloudRecordingView extends StatelessWidget {
  const CloudRecordingView({super.key});

  Future<void> _open(BuildContext context, String cameraId) async {
    await context.push(CloudRecordingPaths.camera(cameraId));
    if (context.mounted) await context.read<CloudRecordingCubit>().load();
  }

  Future<void> _signIn(BuildContext context) async {
    await context.push(AccountPaths.account);
    if (!context.mounted) return;
    unawaited(context.read<HubLinkCubit?>()?.check());
    await context.read<CloudRecordingCubit>().load();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final cubit = context.read<CloudRecordingCubit>();
    // Phone only links on its first plan, so only a bundle waits for it.
    final link = context.watch<HubLinkCubit?>()?.state;
    final unlinked = HubLinkCard.shows(link);
    return BlocConsumer<CloudRecordingCubit, CloudRecordingState>(
      listenWhen: (a, b) => a.coverFailureId != b.coverFailureId,
      listener: (context, s) => showFailure(context, s.coverFailure),
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.cloudRecordingTitle)),
        body: RefreshIndicator(
          onRefresh: cubit.refresh,
          child: ListView(
            key: const Key('cloudRecording.list'),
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
                CsSkeleton(height: 320, radius: t.radii.cardBr)
              else if (s.signedOut)
                CsEmptyState(
                  icon: CsIconsFill.cloud,
                  title: l.cloudRecordingSignInTitle,
                  helper: l.cloudRecordingSignInHelper,
                  actionLabel: l.accountSignIn,
                  actionKey: const Key('cloudRecording.signIn'),
                  onAction: () => unawaited(_signIn(context)),
                )
              else if (s.unavailable)
                CsEmptyState(
                  key: const Key('cloudRecording.unavailable'),
                  icon: CsIconsFill.cloudSlash,
                  title: l.cloudRecordingUnavailableTitle,
                  helper: l.cloudRecordingUnavailableHelper,
                )
              else ...[
                if (!s.phoneOnly || s.hasBundle)
                  HubLinkCard(onLinked: () => unawaited(cubit.load())),
                CsEntrance(
                  child: s.plans == null && s.cloudFailure != null
                      ? _CloudFailureCard(failure: s.cloudFailure!)
                      : _PlanCard(state: s, locale: locale),
                ),
                // Paid for, and not recording yet: never "recorded". An
                // unlinked hub has its own card.
                if (s.waiting && !unlinked && s.recording != null) ...[
                  const SizedBox(height: CsSpace.s12),
                  _HubWaitCard(late: s.late, phoneOnly: s.phoneOnly),
                ],
                CsSectionHeader(title: l.cloudRecordingCameras),
                CsEntrance(
                  index: 1,
                  child: CsGroup(
                    children: [
                      for (final r in s.rows)
                        CsRow(
                          key: Key('cloudRecording.camera.${r.cameraId}'),
                          icon: switch (r.status) {
                            CloudStatus.active ||
                            CloudStatus.included => CsIconsFill.cloudArrowUp,
                            CloudStatus.pending ||
                            CloudStatus.starting => CsIconsFill.hourglass,
                            CloudStatus.ended => CsIconsFill.cloudSlash,
                            CloudStatus.off ||
                            CloudStatus.leftOut => CsIconsFill.videoCamera,
                          },
                          title: r.name,
                          value: switch (r.status) {
                            CloudStatus.off => l.cloudRecordingOff,
                            CloudStatus.ended => l.cloudRecordingEndedShort,
                            // Its switch (or what it waits for) says it.
                            CloudStatus.included || CloudStatus.leftOut => null,
                            CloudStatus.starting when r.priceCents == 0 => null,
                            _ => l.cloudRecordingPerMonth(
                              priceLabel(r.priceCents, locale),
                            ),
                          },
                          subtitle: switch (r.status) {
                            // Phone only: a camera that can't upload itself.
                            _ when r.needsHub => l.settingsHubOnlyBadge,
                            CloudStatus.included when r.uploadingNow =>
                              l.cloudRecordingRecordingNow,
                            CloudStatus.included => l.cloudRecordingIncluded,
                            CloudStatus.leftOut => l.cloudRecordingLeftOut,
                            CloudStatus.starting when unlinked =>
                              l.cloudRecordingAfterLink,
                            CloudStatus.starting => l.cloudRecordingStarting,
                            CloudStatus.active when r.selfUpload =>
                              l.cloudRecordingSelfUploading,
                            CloudStatus.pending =>
                              l.cloudRecordingWaitingPayment,
                            CloudStatus.ended when r.deleteAt != null =>
                              l.cloudRecordingClipsUntil(
                                shortDate(r.deleteAt!, locale),
                              ),
                            CloudStatus.active when r.changePending =>
                              l.cloudRecordingWaitingPayment,
                            CloudStatus.active when r.uploadingNow =>
                              l.cloudRecordingRecordingNow,
                            _ => null,
                          },
                          trailing: r.canCover
                              ? Semantics(
                                  label: r.name,
                                  child: Switch(
                                    key: Key(
                                      'cloudRecording.cover.${r.cameraId}',
                                    ),
                                    value: r.status != CloudStatus.leftOut,
                                    onChanged: s.covering != null
                                        ? null
                                        : (on) => unawaited(
                                            cubit.cover(r.cameraId, on: on),
                                          ),
                                  ),
                                )
                              : null,
                          onTap: () => unawaited(
                            r.needsHub
                                ? showNeedsHub(
                                    context,
                                    HubOnly.cloudRecording,
                                    cameraId: r.cameraId,
                                  )
                                : _open(context, r.cameraId),
                          ),
                        ),
                    ],
                  ),
                ),
                // Cameras that upload themselves: sealed with your key.
                if (s.phoneOnly) const ClipKeysSection(),
                CsSectionHeader(title: l.cloudRecordingLapseTitle),
                CsEntrance(
                  index: 2,
                  child: CsGroup(
                    children: [
                      CsRow(
                        icon: CsIconsFill.cloudSlash,
                        title: l.cloudRecordingLapseUploads,
                      ),
                      CsRow(
                        icon: CsIconsFill.hardDrive,
                        // Phone only: no hub records; the camera's card does.
                        title: s.phoneOnly
                            ? l.cloudRecordingLapseCard
                            : l.cloudRecordingLapseHub,
                      ),
                      CsRow(
                        icon: CsIconsFill.clockCountdown,
                        title: l.cloudRecordingLapseClips,
                      ),
                    ],
                  ),
                ),
                if (s.hubFailure case final f?) ...[
                  const SizedBox(height: CsSpace.s16),
                  CsFootnote(failureText(l, f)),
                ],
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// The account's plan: what it pays a month, and how many cameras.
class _PlanCard extends StatelessWidget {
  const _PlanCard({required this.state, required this.locale});

  final CloudRecordingState state;
  final String locale;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final paid = state.paidCents;
    final bundled = state.hasBundle;
    return CsCard(
      key: const Key('cloudRecording.plan'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(l.cloudRecordingYourPlan, style: t.text.caption),
          const SizedBox(height: CsSpace.s4),
          Text(switch (state.tier) {
            final tier? when bundled => bundleName(l, tier),
            _ when bundled => l.cloudRecordingBundle,
            _ when paid == null => l.cloudRecordingOff,
            _ => l.cloudRecordingPerMonth(priceLabel(paid, locale)),
          }, style: t.text.title),
          const SizedBox(height: CsSpace.s4),
          Text(
            joinDot([
              if (bundled && !state.hubKnown)
                l.cloudRecordingCameraCount(state.recorded)
              else if (bundled)
                l.cloudRecordingBundleCameras(
                  state.recorded,
                  state.cameras.length,
                )
              else
                l.cloudRecordingCameraCount(state.planned),
              if (paid != null && bundled)
                l.cloudRecordingPerMonth(priceLabel(paid, locale))
              else if (paid != null)
                l.cloudRecordingRoundedUp,
            ]),
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
          if (state.plans?.subscription != null) ...[
            const SizedBox(height: CsSpace.s12),
            CsButton.secondary(
              key: const Key('cloudRecording.manage'),
              label: l.cloudRecordingManage,
              size: CsButtonSize.compact,
              expand: false,
              onPressed: () =>
                  unawaited(context.read<CloudRecordingCubit>().manage()),
            ),
          ],
        ],
      ),
    );
  }
}

/// The plan is paid for and the hub doesn't have it yet: a short wait, then
/// Retry.
class _HubWaitCard extends StatelessWidget {
  const _HubWaitCard({required this.late, required this.phoneOnly});

  final bool late;
  final bool phoneOnly;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('cloudRecording.hubWait'),
      child: Row(
        children: [
          Icon(
            late ? CsIconsFill.warning : CsIconsFill.hourglass,
            color: late ? t.colors.warning : t.colors.inkMuted,
          ),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Text(switch ((late, phoneOnly)) {
              (false, false) => l.cloudRecordingHubStarting,
              (false, true) => l.cloudRecordingHubStartingPhone,
              (true, false) => l.cloudRecordingHubLate,
              (true, true) => l.cloudRecordingHubLatePhone,
            }, style: t.text.body),
          ),
          if (late) ...[
            const SizedBox(width: CsSpace.s12),
            CsButton(
              key: const Key('cloudRecording.askHub'),
              label: l.commonRetry,
              size: CsButtonSize.compact,
              expand: false,
              onPressed: () =>
                  unawaited(context.read<CloudRecordingCubit>().retry()),
            ),
          ],
        ],
      ),
    );
  }
}

/// The account's plans couldn't be read (offline): why, and Retry. Saying
/// "Off" here would send someone with a plan to buy another.
class _CloudFailureCard extends StatelessWidget {
  const _CloudFailureCard({required this.failure});

  final AppFailure failure;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('cloudRecording.offline'),
      child: Row(
        children: [
          Icon(CsIconsFill.cloudSlash, color: t.colors.warning),
          const SizedBox(width: CsSpace.s12),
          Expanded(child: Text(failureText(l, failure), style: t.text.body)),
          const SizedBox(width: CsSpace.s12),
          CsButton(
            key: const Key('cloudRecording.retry'),
            label: l.commonRetry,
            size: CsButtonSize.compact,
            expand: false,
            onPressed: () =>
                unawaited(context.read<CloudRecordingCubit>().load()),
          ),
        ],
      ),
    );
  }
}
