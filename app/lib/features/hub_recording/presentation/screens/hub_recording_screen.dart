import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/cloud_recording_labels.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/schedule_sheet.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/hub_recording_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/hub_recording_labels.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class HubRecordingScreen extends StatelessWidget {
  const HubRecordingScreen({
    required this.cameraId,
    this.cameraName,
    super.key,
  });
  final String cameraId;
  final String? cameraName;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      // Owners and admins, like every camera settings page.
      if (!hub.role.manages) {
        final l = context.l10n;
        return Scaffold(
          appBar: CsAppBar(
            title: Text(
              !phoneOnlyActive()
                  ? l.hubRecordingTitle
                  : onThisComputer()
                  ? l.desktopHubRecordingTitle
                  : l.hubRecordingTitlePhone,
            ),
          ),
          body: CsEmptyState(
            key: const Key('hubRecording.managersOnly'),
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = GetIt.I<HubRecordingCubit>(
            param1: hub,
            param2: cameraId,
          );
          unawaited(cubit.load());
          return cubit;
        },
        child: HubRecordingView(
          cameraName: cameraName,
          phone: phoneOnlyActive(),
        ),
      );
    },
  );
}

/// Camera settings → Recording → "Record to the hub" (ADR 0036): off,
/// events, 24/7 or a schedule; the stream; the days kept. In Phone only the
/// hub is this phone, which records only while the app runs.
class HubRecordingView extends StatelessWidget {
  const HubRecordingView({this.cameraName, this.phone = false, super.key});
  final String? cameraName;

  /// The hub is this app's own (Phone only, not Use as hub).
  final bool phone;

  Future<void> _schedule(
    BuildContext context, {
    RecordSchedule? initial,
  }) async {
    final cubit = context.read<HubRecordingCubit>();
    final picked = await showCsSheet<RecordSchedule>(
      context,
      title: context.l10n.cloudRecordingScheduleTitle,
      scrollable: true,
      builder: (_) => ScheduleSheet(initial: initial),
    );
    if (picked != null) await cubit.setSchedule(picked);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final cubit = context.read<HubRecordingCubit>();
    return BlocConsumer<HubRecordingCubit, HubRecordingState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        if (s.effect == HubRecordingEffect.failed) {
          showFailure(context, s.failure);
        }
      },
      builder: (context, s) {
        final rec = s.recording;
        final plan = s.plan;
        return Scaffold(
          appBar: CsAppBar(
            title: Text(
              !phone
                  ? l.hubRecordingTitle
                  : PlatformCaps.current.desktop
                  ? l.desktopHubRecordingTitle
                  : l.hubRecordingTitlePhone,
            ),
          ),
          body: ListView(
            key: const Key('hubRecording.list'),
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
              if (cameraName case final name?) ...[
                Text(
                  name,
                  style: t.text.caption.copyWith(color: t.colors.inkMuted),
                ),
                const SizedBox(height: CsSpace.s8),
              ],
              if (s.loading)
                CsSkeleton(height: 360, radius: t.radii.cardBr)
              else if (rec == null || plan == null)
                CsEmptyState(
                  icon: CsIconsFill.warningCircle,
                  title: failureText(l, s.failure),
                  actionLabel: l.commonRetry,
                  onAction: () => unawaited(cubit.load()),
                )
              else ...[
                _StatusCard(recording: rec, phone: phone, locale: locale),
                if (phone) ...[
                  const SizedBox(height: CsSpace.s4),
                  CsFootnote(
                    l.hubRecordingPhoneNote,
                    key: const Key('hubRecording.phoneNote'),
                    infoKey: const Key('hubRecording.phoneNote.info'),
                    infoTooltip: l.settingsHubOnlyInfo,
                    onInfo: () =>
                        unawaited(showNeedsHub(context, HubOnly.recordToPhone)),
                  ),
                ],
                CsSectionHeader(title: l.hubRecordingRecord),
                // Chips, not a segmented control: at large text they wrap
                // whole instead of breaking words.
                Wrap(
                  key: const Key('hubRecording.record'),
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [
                    for (final r in LocalRecord.values)
                      if (s.canContinuous || !r.isContinuous)
                        CsChip(
                          key: Key('hubRecording.record.${r.name}'),
                          icon: localRecordIcon(r),
                          label: localRecordLabel(l, r),
                          selected: plan.record == r,
                          onTap: () => unawaited(
                            r == LocalRecord.schedule && plan.schedule == null
                                ? _schedule(context)
                                : cubit.setRecord(r),
                          ),
                        ),
                  ],
                ),
                const SizedBox(height: CsSpace.s8),
                Text(
                  s.canContinuous
                      ? localRecordHint(l, plan.record)
                      : l.hubRecordingBattery,
                  key: const Key('hubRecording.recordHint'),
                  style: t.text.caption.copyWith(color: t.colors.inkMuted),
                ),
                // ---- Sound in the hub's video (2026-10-17) ----
                if (rec.audio case final audio?) ...[
                  const SizedBox(height: CsSpace.s12),
                  CsGroup(
                    children: [
                      CsSwitchRow(
                        key: const Key('hubRecording.audio'),
                        icon: CsIconsFill.speakerHigh,
                        title: l.clipAudioRecord,
                        subtitle: !audio.available && audio.followsCamera
                            ? l.clipAudioCameraOff
                            : !audio.available
                            ? l.clipAudioNone
                            : audio.followsCamera
                            ? l.clipAudioFollows
                            : l.clipAudioHint,
                        value: plan.audio,
                        onChanged: audio.available || plan.audio
                            ? (on) => unawaited(cubit.setAudio(on: on))
                            : null,
                      ),
                    ],
                  ),
                ],
                if (plan.record == LocalRecord.schedule) ...[
                  const SizedBox(height: CsSpace.s12),
                  CsGroup(
                    children: [
                      CsRow(
                        key: const Key('hubRecording.when'),
                        icon: CsIconsFill.calendarDots,
                        title: l.hubRecordingWhen,
                        subtitle: scheduleLabel(l, plan.schedule, locale),
                        onTap: () => unawaited(
                          _schedule(context, initial: plan.schedule),
                        ),
                      ),
                    ],
                  ),
                ],
                if (plan.record.isContinuous) ...[
                  CsSectionHeader(title: l.hubRecordingVideo),
                  Wrap(
                    key: const Key('hubRecording.stream'),
                    spacing: CsSpace.s8,
                    runSpacing: CsSpace.s8,
                    children: [
                      for (final k in [StreamKind.sub, StreamKind.main])
                        // A single-stream camera records Standard (HD only
                        // while someone watches it): no HD to pick.
                        if (k == StreamKind.sub ||
                            s.canHd ||
                            plan.stream == StreamKind.main)
                          CsChip(
                            key: Key('hubRecording.stream.${k.name}'),
                            icon: k == StreamKind.main
                                ? CsIconsFill.filmReel
                                : CsIconsFill.filmStrip,
                            label: streamLabel(l, k),
                            selected: plan.stream == k,
                            onTap: k == StreamKind.main && !s.canHd
                                ? null
                                : () => unawaited(cubit.setStream(k)),
                          ),
                    ],
                  ),
                  if (rec.singleStream) ...[
                    const SizedBox(height: CsSpace.s8),
                    Text(
                      l.hubRecordingSingleStream,
                      key: const Key('hubRecording.singleStream'),
                      style: t.text.caption.copyWith(color: t.colors.inkMuted),
                    ),
                  ],
                  CsSectionHeader(title: l.hubRecordingKeep),
                  Wrap(
                    key: const Key('hubRecording.keep'),
                    spacing: CsSpace.s8,
                    runSpacing: CsSpace.s8,
                    children: [
                      for (final d in {
                        ...LocalRecordingPlan.retentions,
                        plan.retentionDays,
                      }.toList()..sort())
                        CsChip(
                          key: Key('hubRecording.keep.$d'),
                          label: l.hubRecordingDays(d),
                          selected: plan.retentionDays == d,
                          onTap: () => unawaited(cubit.setRetention(d)),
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

/// What the camera's recording does now, and what's kept.
class _StatusCard extends StatelessWidget {
  const _StatusCard({
    required this.recording,
    required this.phone,
    required this.locale,
  });

  final LocalRecording recording;
  final bool phone;
  final String locale;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final st = recording.status;
    final plan = recording.plan;
    final (icon, color, title) = switch (plan.record) {
      LocalRecord.off => (
        CsIconsFill.videoCameraSlash,
        t.colors.inkMuted,
        l.hubRecordingStatusOff,
      ),
      LocalRecord.events => (
        CsIconsFill.lightning,
        t.colors.primary,
        l.hubRecordingStatusEvents,
      ),
      _ when st.capturing => (
        CsIconsFill.record,
        t.colors.live,
        l.hubRecordingStatusCapturing,
      ),
      _ when st.recording => (
        CsIconsFill.hourglassMedium,
        t.colors.warning,
        gapReasonLabel(l, st.reason ?? GapReason.noVideo, phone: phone),
      ),
      _ => (CsIconsFill.moonStars, t.colors.inkMuted, l.hubRecordingStatusIdle),
    };
    final stored = st.segments > 0
        ? l.hubRecordingStored(st.segments, formatBytes(st.bytes))
        : null;
    return CsCard(
      key: const Key('hubRecording.status'),
      child: Row(
        children: [
          Icon(icon, color: color, size: 28),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: t.text.headline),
                if (st.capturing && st.stream != null)
                  Text(
                    streamLabel(l, st.stream!),
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
                if (st.waitingSince case final since? when !st.capturing)
                  Text(
                    l.hubRecordingSince(clockTime(since, locale)),
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
                if (stored != null)
                  Text(
                    stored,
                    key: const Key('hubRecording.stored'),
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
