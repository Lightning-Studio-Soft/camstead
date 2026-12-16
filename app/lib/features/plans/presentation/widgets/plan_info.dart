import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// What a plan's line means, behind its info button.
enum PlanInfo { relay, backup, sync, history, recording }

/// A short sheet: what it is, what's free, and whether it needs a hub at
/// home (in Phone only it does, for relay, backup and recording).
Future<void> showPlanInfo(BuildContext context, PlanInfo topic) =>
    showCsSheet<void>(
      context,
      title: planInfoTitle(context.l10n, topic),
      scrollable: true,
      builder: (_) => PlanInfoBody(topic: topic, phoneOnly: phoneOnlyActive()),
    );

String planInfoTitle(AppLocalizations l, PlanInfo topic) => switch (topic) {
  PlanInfo.relay => l.plansInfoRelayTitle,
  PlanInfo.backup => l.plansFeatureBackup,
  PlanInfo.sync => l.plansFeatureSync,
  PlanInfo.history => l.plansInfoHistoryTitle,
  PlanInfo.recording => l.plansInfoRecordingTitle,
};

class PlanInfoBody extends StatelessWidget {
  const PlanInfoBody({required this.topic, this.phoneOnly = false, super.key});
  final PlanInfo topic;

  /// No hub at home: say what needs one.
  final bool phoneOnly;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final rows = <(IconData, String, String)>[
      ...switch (topic) {
        PlanInfo.relay => [
          (
            CsIconsFill.arrowsLeftRight,
            l.plansInfoRelayDirect,
            l.plansInfoRelayDirectHelper,
          ),
          (CsIconsFill.cloud, l.plansInfoRelayVia, l.plansInfoRelayViaHelper),
          (CsIconsFill.gift, l.plansInfoRelayFree, l.plansInfoRelayFreeHelper),
          (
            CsIconsFill.houseLine,
            l.plansInfoRelayHome,
            l.plansInfoRelayHomeHelper,
          ),
        ],
        PlanInfo.backup => [
          (
            CsIconsFill.lockKey,
            l.plansInfoBackupWhat,
            l.plansInfoBackupWhatHelper,
          ),
          (
            CsIconsFill.arrowCounterClockwise,
            l.plansInfoBackupRestore,
            l.plansInfoBackupRestoreHelper,
          ),
          (
            CsIconsFill.calendarBlank,
            l.plansInfoBackupKept,
            l.plansInfoBackupKeptHelper,
          ),
        ],
        PlanInfo.sync => [
          (CsIconsFill.palette, l.plansInfoSyncWhat, l.plansInfoSyncWhatHelper),
        ],
        PlanInfo.history => [
          (
            CsIconsFill.bellRinging,
            l.plansInfoHistoryWhat,
            l.plansInfoHistoryWhatHelper,
          ),
          (
            CsIconsFill.gauge,
            l.plansInfoHistoryLimits,
            l.plansInfoHistoryLimitsHelper,
          ),
        ],
        PlanInfo.recording => [
          (
            CsIconsFill.videoCamera,
            l.plansInfoRecordingWhat,
            l.plansInfoRecordingWhatHelper,
          ),
          (
            CsIconsFill.slidersHorizontal,
            l.plansInfoRecordingChoose,
            l.plansInfoRecordingChooseHelper,
          ),
          // Without a hub there's nothing to seal the clips with.
          if (!phoneOnly)
            (
              CsIconsFill.lockKey,
              l.plansInfoRecordingSealed,
              l.plansInfoRecordingSealedHelper,
            ),
          (
            CsIconsFill.receipt,
            l.plansInfoRecordingSeparate,
            l.plansInfoRecordingSeparateHelper,
          ),
        ],
      },
      // Phone only: recording goes on, the camera uploads (ADR 0034).
      if (phoneOnly && topic == PlanInfo.recording)
        (
          CsIconsFill.cloudArrowUp,
          l.plansInfoRecordingSelfUpload,
          l.plansInfoRecordingSelfUploadHelper,
        ),
      if (phoneOnly &&
          topic != PlanInfo.sync &&
          topic != PlanInfo.history &&
          topic != PlanInfo.recording)
        (
          CsIconsFill.hardDrives,
          l.settingsHubOnlyTitle,
          switch (topic) {
            PlanInfo.relay => l.plansInfoRelayNeedsHub,
            PlanInfo.backup => l.plansInfoBackupNeedsHub,
            _ => l.settingsHubOnlyCloudRecording,
          },
        ),
    ];
    return CsGroup(
      children: [
        for (final (icon, title, helper) in rows)
          CsRow(icon: icon, title: title, subtitle: helper, showChevron: false),
      ],
    );
  }
}
