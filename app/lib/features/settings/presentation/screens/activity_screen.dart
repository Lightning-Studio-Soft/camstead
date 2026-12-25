import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/settings/presentation/cubit/activity_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class ActivityScreen extends StatelessWidget {
  const ActivityScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<ActivityCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: const ActivityView(),
    ),
  );
}

/// "Watched Front Door", "Set to Away"…: the action, without who did it.
/// [phone]: Phone only, where the hub is this phone's own.
String activityTitle(AppLocalizations l, AuditEntry e, {bool phone = false}) {
  final s = e.subject ?? '';
  final on = e.detail == 'on';
  return switch (e.action) {
    AuditAction.paired => l.settingsActivityPaired,
    AuditAction.deviceRemoved => l.settingsActivityDeviceRemoved(s),
    AuditAction.inviteCreated => l.settingsActivityInvite,
    AuditAction.hubRenamed =>
      phone ? l.settingsActivityHubRenamedPhone : l.settingsActivityHubRenamed,
    AuditAction.mode =>
      e.detail == 'away' ? l.settingsActivityAway : l.settingsActivityHome,
    AuditAction.automationSaved => l.settingsActivityAutomation,
    AuditAction.cameraAdded => l.settingsActivityCameraAdded(s),
    AuditAction.cameraRenamed => l.settingsActivityCameraRenamed(s),
    AuditAction.cameraRemoved => l.settingsActivityCameraRemoved(s),
    AuditAction.cameraSettings => l.settingsActivityCameraSettings(s),
    AuditAction.privacy =>
      on ? l.settingsActivityPrivacyOn(s) : l.settingsActivityPrivacyOff(s),
    AuditAction.light =>
      on ? l.settingsActivityLightOn(s) : l.settingsActivityLightOff(s),
    AuditAction.siren =>
      on ? l.settingsActivitySirenOn(s) : l.settingsActivitySirenOff(s),
    AuditAction.watched => l.settingsActivityWatched(s),
    AuditAction.talked => l.settingsActivityTalked(s),
    AuditAction.recordingStarted => l.settingsActivityRecorded(s),
    AuditAction.recordingStopped => l.settingsActivityStoppedRecording(s),
    AuditAction.eventDeleted => l.settingsActivityEventDeleted,
    AuditAction.clipDeleted => l.settingsActivityClipDeleted,
    AuditAction.storageSaved => l.settingsActivityStorage,
    AuditAction.cloudChanged => l.settingsActivityCloud,
    AuditAction.roleChanged => l.settingsActivityRoleChanged(s),
    AuditAction.accessChanged => l.settingsActivityAccessChanged(s),
    AuditAction.groupCreated => l.settingsActivityGroupCreated(s),
    AuditAction.groupChanged => l.settingsActivityGroupChanged(s),
    AuditAction.groupDeleted => l.settingsActivityGroupDeleted(s),
    AuditAction.accountLinked => l.settingsActivityAccountLinked,
    AuditAction.accountUnlinked => l.settingsActivityAccountUnlinked,
    // Before ADR 0126 only owners could, and the detail always said so.
    AuditAction.rejoined =>
      e.detail == null || e.detail == 'owner'
          ? l.settingsActivityRejoined
          : l.settingsActivityRejoinedMember,
    AuditAction.restored => l.settingsActivityRestored,
    AuditAction.joinApproved => l.settingsActivityJoinApproved(s),
    AuditAction.emailSaved => l.emailActivitySaved,
    // Automations (ADR 0038).
    AuditAction.automationChanged => l.automationsActivityChanged(s),
    AuditAction.automationRan =>
      e.detail == 'failed'
          ? l.automationsActivityFailed(s)
          : l.automationsActivityRan(s),
    // ---- media and storage (2026-10-17)
    AuditAction.cardFormatted => l.cardActivityFormatted(s),
    // Camera time from the hub (ADR 0043).
    AuditAction.hubTimeChanged => switch (e.detail) {
      'on' =>
        !phone
            ? l.timeP2pActivityOn
            : PlatformCaps.current.desktop
            ? l.desktopActivityTimeOn
            : l.timeP2pActivityOnPhone,
      'off' => l.timeP2pActivityOff,
      final zone =>
        phone
            ? l.timeP2pActivityZonePhone(zone ?? '')
            : l.timeP2pActivityZone(zone ?? ''),
    },
    // Access requests (ADR 0107).
    AuditAction.pairRequested => l.pairRequestsActivityAsked,
    AuditAction.pairApproved => l.pairRequestsActivityApproved(s),
    AuditAction.pairDenied => l.pairRequestsActivityDenied(s),
    // AI and sound alerts switched (2026-12-05, ADR 0113, 0117).
    AuditAction.aiSwitched => _aiSwitched(l, e),
    AuditAction.soundSwitched => switch (e.detail) {
      'loud on' => l.soundAlertsActivityLoudOn(s),
      'loud off' => l.soundAlertsActivityLoudOff(s),
      'cry on' => l.soundAlertsActivityCryOn(s),
      'cry off' => l.soundAlertsActivityCryOff(s),
      _ => l.settingsActivityCameraSettings(s),
    },
    AuditAction.unknown => l.settingsActivityOther,
  };
}

IconData activityIcon(AuditEntry e) => switch (e.action) {
  AuditAction.paired || AuditAction.inviteCreated => CsIconsFill.userPlus,
  AuditAction.deviceRemoved => CsIconsFill.userMinus,
  AuditAction.hubRenamed => CsIconsFill.houseLine,
  AuditAction.mode =>
    e.detail == 'away' ? CsIconsFill.shieldCheck : CsIconsFill.house,
  AuditAction.automationSaved => CsIconsFill.calendar,
  AuditAction.cameraAdded ||
  AuditAction.cameraRenamed ||
  AuditAction.cameraRemoved => CsIconsFill.videoCamera,
  AuditAction.cameraSettings => CsIconsFill.gear,
  AuditAction.privacy => CsIconsFill.eyeSlash,
  AuditAction.light => CsIconsFill.lightbulb,
  AuditAction.siren => CsIconsFill.siren,
  AuditAction.watched => CsIconsFill.eye,
  AuditAction.talked => CsIconsFill.microphone,
  AuditAction.recordingStarted ||
  AuditAction.recordingStopped => CsIconsFill.record,
  AuditAction.eventDeleted || AuditAction.clipDeleted => CsIconsFill.trash,
  AuditAction.storageSaved => CsIconsFill.hardDrives,
  AuditAction.cloudChanged => CsIconsFill.globe,
  AuditAction.roleChanged || AuditAction.accessChanged => CsIconsFill.userGear,
  AuditAction.groupCreated ||
  AuditAction.groupChanged ||
  AuditAction.groupDeleted => CsIconsFill.folders,
  AuditAction.accountLinked ||
  AuditAction.accountUnlinked => CsIconsFill.userCircleCheck,
  AuditAction.rejoined => CsIconsFill.userCircle,
  AuditAction.restored => CsIconsFill.cloudArrowDown,
  AuditAction.joinApproved => CsIconsFill.userPlus,
  AuditAction.emailSaved => CsIconsFill.envelopeSimple,
  AuditAction.automationChanged ||
  AuditAction.automationRan => CsIconsFill.flowArrow,
  // ---- media and storage (2026-10-17)
  AuditAction.cardFormatted => CsIconsFill.simCard,
  AuditAction.hubTimeChanged => CsIconsFill.clock,
  AuditAction.pairRequested || AuditAction.pairApproved => CsIconsFill.userPlus,
  AuditAction.pairDenied => CsIconsFill.userMinus,
  AuditAction.aiSwitched => CsIconsFill.sparkle,
  AuditAction.soundSwitched => CsIconsFill.speakerHigh,
  AuditAction.unknown => CsIconsFill.info,
};

/// The hub's activity log, by day.
class ActivityView extends StatelessWidget {
  const ActivityView({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    final cubit = context.read<ActivityCubit>();
    final phone = phoneOnlyActive();
    return BlocBuilder<ActivityCubit, ActivityState>(
      builder: (context, s) {
        final days = <DateTime, List<AuditEntry>>{};
        for (final e in s.entries) {
          final d = e.at.toLocal();
          days.putIfAbsent(DateTime(d.year, d.month, d.day), () => []).add(e);
        }
        return Scaffold(
          appBar: CsAppBar(title: Text(l.settingsActivity)),
          body: ListView(
            key: const Key('activity.list'),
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
              else if (s.entries.isEmpty)
                CsEmptyState(
                  icon: CsIconsFill.clockCounterClockwise,
                  title: l.settingsActivityEmpty,
                )
              else
                for (final (i, MapEntry(key: day, value: entries))
                    in days.entries.indexed) ...[
                  CsSectionHeader(
                    title: dayLabel(l, day, now, locale),
                    padding: EdgeInsets.only(
                      top: i == 0 ? CsSpace.s4 : CsSpace.s16,
                      bottom: CsSpace.s8,
                    ),
                  ),
                  CsEntrance(
                    index: i,
                    child: CsGroup(
                      children: [
                        for (final e in entries)
                          CsRow(
                            key: Key('activity.${e.id}'),
                            icon: activityIcon(e),
                            title: activityTitle(l, e, phone: phone),
                            subtitle: joinDot([
                              e.actor,
                              clockTime(e.at, locale),
                            ]),
                            showChevron: false,
                          ),
                      ],
                    ),
                  ),
                ],
              if (s.hasMore) ...[
                const SizedBox(height: CsSpace.s16),
                CsButton.secondary(
                  key: const Key('activity.more'),
                  label: l.settingsActivityMore,
                  loading: s.loadingMore,
                  onPressed: () => unawaited(cubit.loadMore()),
                ),
              ],
            ],
          ),
        );
      },
    );
  }
}

/// The hub's AI switched: a task for the whole hub (`detection on`), or a
/// camera's use of it (`on` | `off`, the camera as the subject).
String _aiSwitched(AppLocalizations l, AuditEntry e) {
  final s = e.subject;
  final detail = e.detail ?? '';
  if (s != null) {
    return detail == 'on'
        ? l.localAiActivityCameraOn(s)
        : l.localAiActivityCameraOff(s);
  }
  final [task, state] = detail.split(' ').length == 2
      ? detail.split(' ')
      : [detail, ''];
  final name = switch (task) {
    'detection' => l.localAiDetection,
    'search' => l.localAiSearch,
    'captions' => l.localAiCaptions,
    // Cloud AI switched on the hub itself (`cloud on`, 2026-12-10).
    'cloud' => l.cloudAiTitle,
    _ => task,
  };
  return state == 'off'
      ? l.localAiActivityTaskOff(name)
      : l.localAiActivityTaskOn(name);
}
