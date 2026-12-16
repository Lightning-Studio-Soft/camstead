import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/cloud_recording_labels.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/schedule_sheet.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart'
    show bundleName;
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class PlanBuilderScreen extends StatelessWidget {
  const PlanBuilderScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      key: ValueKey(cameraId),
      create: (_) {
        final cubit = GetIt.I<PlanBuilderCubit>(param1: hub, param2: cameraId);
        unawaited(cubit.load());
        return cubit;
      },
      child: HubLinkScope(hub: hub, child: const PlanBuilderView()),
    ),
  );
}

/// One camera's cloud recording plan: streams, what to record and when,
/// how long to keep it, and the price as it changes.
class PlanBuilderView extends StatefulWidget {
  const PlanBuilderView({super.key});

  @override
  State<PlanBuilderView> createState() => _PlanBuilderViewState();
}

class _PlanBuilderViewState extends State<PlanBuilderView> {
  /// Linked since Save was tapped: refused again, it says so instead of
  /// asking in circles.
  bool _linked = false;

  /// The hub isn't the account's: offers the link here, then saves the plan
  /// the person asked for.
  Future<void> _link(BuildContext context) async {
    final l = context.l10n;
    if (_linked || context.read<HubLinkCubit?>() == null) {
      CsToast.show(context, l.cloudRecordingNotOwner, kind: CsToastKind.error);
      return;
    }
    if (!await ensureHubLinked(context) || !context.mounted) return;
    _linked = true;
    await _save(context, context.read<PlanBuilderCubit>().state);
  }

  void _effect(BuildContext context, PlanBuilderState s) {
    final l = context.l10n;
    switch (s.effect) {
      case PlanBuilderEffect.saved:
        CsToast.show(context, l.cloudRecordingSaved, kind: CsToastKind.success);
      case PlanBuilderEffect.removed:
        CsToast.show(context, l.cloudRecordingRemoved);
      case PlanBuilderEffect.waitingPayment:
        CsToast.show(
          context,
          l.cloudRecordingPaymentWaiting,
          kind: CsToastKind.warning,
        );
      case PlanBuilderEffect.tooLarge:
        CsToast.show(
          context,
          l.cloudRecordingTooLarge,
          kind: CsToastKind.error,
        );
      case PlanBuilderEffect.included:
        CsToast.show(
          context,
          l.cloudRecordingIncluded,
          kind: CsToastKind.success,
        );
      case PlanBuilderEffect.notOwner:
        unawaited(_link(context));
      case PlanBuilderEffect.unavailable:
        CsToast.show(
          context,
          l.cloudRecordingUnavailable,
          kind: CsToastKind.error,
        );
      case PlanBuilderEffect.signedOut:
        unawaited(_signIn(context));
      case PlanBuilderEffect.failed:
        showFailure(context, s.failure);
      case null:
        break;
    }
  }

  /// Back from signing in, the account's plans are read.
  Future<void> _signIn(BuildContext context) async {
    await context.push(AccountPaths.account);
    if (!context.mounted) return;
    unawaited(context.read<HubLinkCubit?>()?.check());
    await context.read<PlanBuilderCubit>().load();
  }

  /// The owner's own FTP upload stops for a plan: asked first.
  Future<void> _save(BuildContext context, PlanBuilderState s) async {
    final cubit = context.read<PlanBuilderCubit>();
    if (s.ownFtp == null) {
      await cubit.save();
      return;
    }
    final l = context.l10n;
    final replace = await showCsConfirm(
      context,
      title: l.ftpReplaceTitle,
      helper: l.ftpReplaceHelper,
      confirmLabel: l.ftpReplace,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('cloudRecording.replaceFtp'),
    );
    if (replace) await cubit.save(replaceFtp: true);
  }

  Future<void> _remove(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<PlanBuilderCubit>();
    final yes = await showCsConfirm(
      context,
      title: l.cloudRecordingRemoveTitle,
      helper: l.cloudRecordingRemoveHelper,
      confirmLabel: l.cloudRecordingRemove,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('cloudRecording.removeConfirm'),
    );
    if (yes) await cubit.remove();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    return BlocConsumer<PlanBuilderCubit, PlanBuilderState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: _effect,
      builder: (context, s) {
        final plan = s.plan;
        return Scaffold(
          appBar: CsAppBar(
            title: Text(
              s.cameraName.isEmpty ? l.cloudRecordingTitle : s.cameraName,
            ),
          ),
          body: ListView(
            key: const Key('cloudRecording.builder'),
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
                CsSkeleton(height: 420, radius: t.radii.cardBr)
              else if (s.bundled) ...[
                HubLinkCard(
                  onLinked: () =>
                      unawaited(context.read<PlanBuilderCubit>().load()),
                ),
                _IncludedCard(state: s),
              ] else ...[
                _PriceCard(state: s, locale: locale),
                if (plan?.state == CameraPlanState.ended &&
                    plan?.deleteAt != null) ...[
                  const SizedBox(height: CsSpace.s8),
                  CsFootnote(
                    l.cloudRecordingEnded(shortDate(plan!.deleteAt!, locale)),
                  ),
                ] else if (plan?.pending != null) ...[
                  const SizedBox(height: CsSpace.s8),
                  CsFootnote(l.cloudRecordingWaitingPayment),
                ],
                // No hub to seal the clips at home: the camera uploads them as
                // they are, and the cloud seals them as they arrive when the
                // account has a key (ADR 0035). Neither is end to end.
                if (s.selfUpload) ...[
                  const SizedBox(height: CsSpace.s8),
                  if (s.encrypted)
                    CsFootnote(
                      l.cloudRecordingSelfUploadEncrypted,
                      key: const Key('cloudRecording.encryptedNote'),
                    )
                  else
                    CsFootnote(
                      l.cloudRecordingSelfUploadNote,
                      key: const Key('cloudRecording.selfUploadNote'),
                    ),
                ],
                CsSectionHeader(title: l.cloudRecordingStreams),
                if (s.singleStream) ...[
                  Text(
                    s.selfUpload
                        ? l.cloudRecordingSelfUploadStream
                        : l.cloudRecordingSingleStream,
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
                  const SizedBox(height: CsSpace.s12),
                ],
                for (final k in [StreamKind.main, StreamKind.sub])
                  if (k == StreamKind.main ? s.hasMain : s.hasSub) ...[
                    _StreamCard(kind: k, state: s, locale: locale),
                    const SizedBox(height: CsSpace.s12),
                  ],
                if (s.allDayUploadBps case final bps?) ...[
                  _Warning(text: l.cloudRecordingUploadWarning(rateLabel(bps))),
                  const SizedBox(height: CsSpace.s12),
                ],
                // The camera has one FTP destination (features/ftp).
                if (s.ownFtp != null) ...[
                  _Warning(
                    key: const Key('cloudRecording.ownFtp'),
                    text: l.ftpReplaces,
                  ),
                  const SizedBox(height: CsSpace.s12),
                ],
                _TotalCard(state: s, locale: locale),
                const SizedBox(height: CsSpace.s20),
                CsButton(
                  key: const Key('cloudRecording.save'),
                  // A camera's first plan subscribes it, whatever the
                  // account already pays for; then it's an update.
                  label: s.hasPlan
                      ? l.cloudRecordingUpdate
                      : l.cloudRecordingSubscribe,
                  loading: s.busy,
                  onPressed: s.canSave
                      ? () {
                          _linked = false;
                          unawaited(_save(context, s));
                        }
                      : null,
                ),
                if (s.hasPlan) ...[
                  const SizedBox(height: CsSpace.s8),
                  Center(
                    child: CsButton.ghost(
                      key: const Key('cloudRecording.remove'),
                      label: l.cloudRecordingRemove,
                      onPressed: s.busy
                          ? null
                          : () => unawaited(_remove(context)),
                    ),
                  ),
                ],
                if (plan != null && plan.state != CameraPlanState.pending) ...[
                  const SizedBox(height: CsSpace.s12),
                  CsGroup(
                    children: [
                      CsRow(
                        key: const Key('cloudRecording.clips'),
                        icon: CsIconsFill.filmStrip,
                        title: l.cloudRecordingClips,
                        onTap: () => unawaited(
                          context.push(
                            CloudRecordingPaths.clips(s.cameraId),
                            extra: s.cameraName,
                          ),
                        ),
                      ),
                    ],
                  ),
                ],
              ],
            ],
          ),
        );
      },
    );
  }
}

/// A camera the paid bundle records: the plan's name, the switch that
/// leaves it out, and its clips. No price and nothing to buy.
class _IncludedCard extends StatelessWidget {
  const _IncludedCard({required this.state});

  final PlanBuilderState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<PlanBuilderCubit>();
    final tier = state.tier;
    final covered = cubit.covered;
    final days = (covered?.streams ?? const <StreamPlan>[]).fold(
      0,
      (most, s) => s.retentionDays > most ? s.retentionDays : most,
    );
    final unlinked = HubLinkCard.shows(context.watch<HubLinkCubit?>()?.state);
    final off = covered?.state == CoveredState.off;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsCard(
          key: const Key('cloudRecording.included'),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                tier == null ? l.cloudRecordingBundle : bundleName(l, tier),
                style: t.text.caption,
              ),
              const SizedBox(height: CsSpace.s4),
              Text(
                off ? l.cloudRecordingLeftOut : l.cloudRecordingIncluded,
                style: t.text.title,
              ),
              const SizedBox(height: CsSpace.s4),
              Text(
                l.cloudRecordingIncludedHelper,
                style: t.text.caption.copyWith(color: t.colors.inkMuted),
              ),
            ],
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        CsGroup(
          children: [
            if (covered == null)
              CsRow(
                icon: CsIconsFill.hourglass,
                title: unlinked
                    ? l.cloudRecordingAfterLink
                    : l.cloudRecordingStarting,
              )
            else
              CsSwitchRow(
                key: const Key('cloudRecording.cover'),
                icon: CsIconsFill.cloudArrowUp,
                title: l.cloudRecordingCover,
                subtitle: days == 0 ? null : l.cloudRecordingCoverKept(days),
                value: !off,
                onChanged: state.busy
                    ? null
                    : (on) => unawaited(cubit.cover(on: on)),
              ),
            if (covered != null)
              CsRow(
                key: const Key('cloudRecording.clips'),
                icon: CsIconsFill.filmStrip,
                title: l.cloudRecordingClips,
                onTap: () => unawaited(
                  context.push(
                    CloudRecordingPaths.clips(state.cameraId),
                    extra: state.cameraName,
                  ),
                ),
              ),
          ],
        ),
      ],
    );
  }
}

/// The camera's price a month, what it keeps and uploads.
class _PriceCard extends StatelessWidget {
  const _PriceCard({required this.state, required this.locale});

  final PlanBuilderState state;
  final String locale;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final q = state.quote;
    final muted = t.text.caption.copyWith(color: t.colors.inkMuted);
    return CsCard(
      key: const Key('cloudRecording.price'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          AnimatedSwitcher(
            duration: CsMotion.of(context, CsMotion.fast),
            child: Text.rich(
              TextSpan(
                children: [
                  TextSpan(
                    text: priceLabel(q.priceCents, locale),
                    style: t.text.display,
                  ),
                  TextSpan(
                    text: ' ${l.cloudRecordingAMonth}',
                    style: t.text.body.copyWith(color: t.colors.inkMuted),
                  ),
                ],
              ),
              key: ValueKey(q.priceCents),
              semanticsLabel: l.cloudRecordingPerMonth(
                priceLabel(q.priceCents, locale),
              ),
            ),
          ),
          const SizedBox(height: CsSpace.s8),
          Text(l.cloudRecordingKept(formatBytes(q.storedBytes)), style: muted),
          Text(
            l.cloudRecordingUploaded(formatBytes(q.uploadedBytes)),
            style: muted,
          ),
          if (state.estimated) ...[
            const SizedBox(height: CsSpace.s8),
            Row(
              children: [
                Icon(CsIconsFill.info, size: 16, color: t.colors.inkMuted),
                const SizedBox(width: CsSpace.s4),
                Expanded(child: Text(l.cloudRecordingEstimated, style: muted)),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

/// One stream: on or off, what it records, when, and for how long.
class _StreamCard extends StatelessWidget {
  const _StreamCard({
    required this.kind,
    required this.state,
    required this.locale,
  });

  final StreamKind kind;
  final PlanBuilderState state;
  final String locale;

  Future<void> _schedule(BuildContext context, StreamPlan plan) async {
    final cubit = context.read<PlanBuilderCubit>();
    final picked = await showCsSheet<RecordSchedule>(
      context,
      title: context.l10n.cloudRecordingScheduleTitle,
      scrollable: true,
      builder: (_) => ScheduleSheet(initial: plan.schedule),
    );
    if (picked != null) cubit.setSchedule(kind, picked);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<PlanBuilderCubit>();
    final plan = state.stream(kind);
    final name = kind.name;
    return CsCard(
      key: Key('cloudRecording.stream.$name'),
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          CsSwitchRow(
            key: Key('cloudRecording.stream.$name.on'),
            icon: kind == StreamKind.main
                ? CsIconsFill.filmReel
                : CsIconsFill.filmStrip,
            title: streamLabel(l, kind),
            subtitle: kind == StreamKind.main
                ? l.cloudRecordingStreamMainHint
                : l.cloudRecordingStreamSubHint,
            value: plan != null,
            onChanged: (on) => cubit.setStream(kind, on: on),
          ),
          AnimatedSize(
            duration: CsMotion.of(context, CsMotion.base),
            curve: CsMotion.fastCurve,
            alignment: Alignment.topCenter,
            child: plan == null
                ? const SizedBox(width: double.infinity)
                : Padding(
                    padding: const EdgeInsets.fromLTRB(
                      CsSpace.s16,
                      0,
                      CsSpace.s16,
                      CsSpace.s16,
                    ),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Text(l.cloudRecordingRecord, style: t.text.caption),
                        const SizedBox(height: CsSpace.s8),
                        // Chips, not a segmented control: at large text
                        // they wrap whole instead of breaking words.
                        Wrap(
                          key: Key('cloudRecording.stream.$name.record'),
                          spacing: CsSpace.s8,
                          runSpacing: CsSpace.s8,
                          children: [
                            for (final w in RecordWhat.values)
                              // No schedules without a hub (ADR 0034).
                              if (!state.selfUpload || w != RecordWhat.schedule)
                                CsChip(
                                  key: Key(
                                    'cloudRecording.stream.$name.record.${w.name}',
                                  ),
                                  icon: switch (w) {
                                    RecordWhat.events => CsIconsFill.lightning,
                                    RecordWhat.continuous =>
                                      CsIconsFill.arrowsClockwise,
                                    RecordWhat.schedule =>
                                      CsIconsFill.calendarDots,
                                  },
                                  label: recordLabel(l, w),
                                  selected: plan.record == w,
                                  onTap: () => cubit.setRecord(kind, w),
                                ),
                          ],
                        ),
                        if (plan.record == RecordWhat.schedule) ...[
                          const SizedBox(height: CsSpace.s12),
                          CsGroup(
                            children: [
                              CsRow(
                                key: Key('cloudRecording.stream.$name.when'),
                                icon: CsIconsFill.calendarDots,
                                title: l.cloudRecordingWhen,
                                subtitle: scheduleLabel(
                                  l,
                                  plan.schedule,
                                  locale,
                                ),
                                onTap: () =>
                                    unawaited(_schedule(context, plan)),
                              ),
                            ],
                          ),
                        ],
                        const SizedBox(height: CsSpace.s16),
                        Text(l.cloudRecordingKeep, style: t.text.caption),
                        const SizedBox(height: CsSpace.s8),
                        Wrap(
                          spacing: CsSpace.s8,
                          runSpacing: CsSpace.s8,
                          children: [
                            for (final d in StreamPlan.retentions)
                              CsChip(
                                key: Key('cloudRecording.stream.$name.keep.$d'),
                                label: l.cloudRecordingDays(d),
                                selected: plan.retentionDays == d,
                                onTap: () => cubit.setRetention(kind, d),
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
          ),
        ],
      ),
    );
  }
}

class _Warning extends StatelessWidget {
  const _Warning({required this.text, super.key});
  final String text;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Container(
      key: key == null ? const Key('cloudRecording.uploadWarning') : null,
      padding: const EdgeInsets.all(CsSpace.s12),
      decoration: BoxDecoration(
        color: t.colors.warning.withValues(alpha: 0.12),
        borderRadius: t.radii.cardBr,
      ),
      child: Row(
        children: [
          Icon(CsIconsFill.warning, size: 20, color: t.colors.warning),
          const SizedBox(width: CsSpace.s8),
          Expanded(child: Text(text, style: t.text.caption)),
        ],
      ),
    );
  }
}

/// The account's total with this draft, and whether saving moves the
/// subscription up or down a tier.
class _TotalCard extends StatelessWidget {
  const _TotalCard({required this.state, required this.locale});

  final PlanBuilderState state;
  final String locale;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final muted = t.text.caption.copyWith(color: t.colors.inkMuted);
    final needed = state.neededCents;
    final paid = state.paidCents;
    return CsCard(
      key: const Key('cloudRecording.total'),
      flat: true,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (needed == null) ...[
            Text(l.cloudRecordingTooLarge, style: t.text.headline),
            Text(l.cloudRecordingTooLargeHelper, style: muted),
          ] else ...[
            Text(
              l.cloudRecordingAllCameras(priceLabel(needed, locale)),
              style: t.text.headline,
            ),
            Text(
              joinDot([
                l.cloudRecordingRoundedUp,
                if (paid != null && state.change == PlanChange.upgrade)
                  l.cloudRecordingUpFrom(priceLabel(paid, locale)),
                if (paid != null && state.change == PlanChange.downgrade)
                  l.cloudRecordingDownFrom(priceLabel(paid, locale)),
              ]),
              key: const Key('cloudRecording.change'),
              style: muted,
            ),
          ],
        ],
      ),
    );
  }
}
