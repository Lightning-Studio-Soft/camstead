import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart' hide CloudStatus;
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/widgets/alert_words.dart';
import 'package:camstead/features/alerts/presentation/widgets/alerts_snooze.dart';
import 'package:camstead/features/alerts/presentation/widgets/phone_alerts.dart';
import 'package:camstead/features/cameras/domain/camera_summary.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_summary_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_summary_labels.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/camera_cloud_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/cloud_recording_labels.dart';
import 'package:camstead/features/hub_recording/hub_recording_routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// How a sheet opens a page of this camera (the camera page reads its tiles
/// again when it shows again).
typedef OpenPage = Future<void> Function(String path, {Object? extra});

/// The hub's recording, named for what records: the hub, this phone or
/// this computer. The cloud's has its own tile.
String hubRecordingLabel(AppLocalizations l) => !phoneOnlyActive()
    ? l.liveTileRecording
    : PlatformCaps.current.desktop
    ? l.liveTileRecordingComputer
    : l.liveTileRecordingPhone;

/// What the cloud says about a camera, in a word or two; null while it
/// isn't known (not read yet, or the cloud doesn't answer).
String? cloudValue(AppLocalizations l, CameraCloudState s) {
  if (!s.known) return null;
  return switch (s.status) {
    CloudStatus.active || CloudStatus.included => l.camerasOn,
    CloudStatus.off => l.cloudRecordingOff,
    CloudStatus.leftOut => l.cloudRecordingLeftOut,
    CloudStatus.starting => l.cloudRecordingStarting,
    CloudStatus.pending => l.cloudRecordingWaitingPayment,
    CloudStatus.ended => l.cloudRecordingEndedShort,
  };
}

/// What this phone's alerts from a camera say: on, off, or until when it is
/// snoozed; Off while this phone can't alert at all; null while it isn't known.
String? alertsValue(
  AppLocalizations l,
  AlertsState s,
  String cameraId,
  String locale,
) {
  // This phone can't alert at all: the sheet's first row is the way to fix it.
  if (s.access == AlertAccess.off) return l.camerasOff;
  final camera = s.camera(cameraId);
  if (!s.known || camera == null) return null;
  final a = s.of(camera);
  // Off wins over a snooze: nothing comes back when that ends.
  if (!a.anyOn) return l.camerasOff;
  return s.snoozed(camera)
      ? l.liveTileAlertsUntil(untilLabel(a.snoozedUntil!, s.now, locale))
      : l.camerasOn;
}

/// A page of the camera, then the sheet closes.
Widget _more(BuildContext sheet, OpenPage open, String path, {Object? extra}) {
  final l = sheet.l10n;
  return CsRow(
    key: const Key('live.sheet.more'),
    icon: CsIcons.sliders,
    title: l.liveSheetMore,
    onTap: () {
      Navigator.of(sheet).pop();
      unawaited(open(path, extra: extra));
    },
  );
}

/// The hub's recording now, and the way to its page.
Future<void> showHubRecordingSheet(
  BuildContext context, {
  required Camera camera,
  required CameraSummaryCubit summary,
  required OpenPage open,
}) {
  final l = context.l10n;
  return showCsSheet<void>(
    context,
    title: hubRecordingLabel(l),
    builder: (sheet) => BlocBuilder<CameraSummaryCubit, CameraSummary>(
      bloc: summary,
      builder: (context, s) => CsGroup(
        children: [
          CsRow(
            key: const Key('live.sheet.recording'),
            icon: CsIconsFill.hardDrives,
            title: l.hubRecordingRecord,
            value: switch (s.record) {
              final r? => recordValue(l, r),
              null => null,
            },
            showChevron: false,
          ),
          _more(
            sheet,
            open,
            HubRecordingPaths.camera(camera.id),
            extra: camera.name,
          ),
        ],
      ),
    ),
  );
}

/// Cloud recording for this camera: the bundle's switch, its plan, or one
/// line and the way to the plans. It never buys or cancels anything.
Future<void> showCameraCloudSheet(
  BuildContext context, {
  required Camera camera,
  required CameraCloudCubit cloud,
  required OpenPage open,
}) {
  final l = context.l10n;
  return showCsSheet<void>(
    context,
    title: l.liveTileCloud,
    scrollable: true,
    builder: (sheet) => BlocConsumer<CameraCloudCubit, CameraCloudState>(
      bloc: cloud,
      listenWhen: (a, b) => a.coverFailureId != b.coverFailureId,
      listener: (context, s) => showFailure(context, s.coverFailure),
      builder: (context, s) {
        final t = context.cs;
        final locale = Localizations.localeOf(context).toString();
        if (s.loading && !s.known) {
          return CsSkeleton(height: 120, radius: t.radii.cardBr);
        }
        if (!s.known) {
          return CsGroup(
            children: [
              CsRow(
                key: const Key('live.cloud.failure'),
                icon: CsIconsFill.cloudSlash,
                title: s.signedOut
                    ? l.cloudRecordingSignInTitle
                    : failureText(l, s.failure),
                showChevron: false,
              ),
              _more(sheet, open, CloudRecordingPaths.overview),
            ],
          );
        }
        final page = CloudRecordingPaths.camera(camera.id);
        if (s.inBundle) {
          return CsGroup(
            children: [
              if (s.canCover)
                CsSwitchRow(
                  key: const Key('live.cloud.cover'),
                  icon: CsIconsFill.cloudArrowUp,
                  title: l.cloudRecordingCover,
                  subtitle: s.keepDays == 0
                      ? null
                      : l.cloudRecordingCoverKept(s.keepDays),
                  value: s.status != CloudStatus.leftOut,
                  onChanged: s.covering
                      ? null
                      : (on) => unawaited(cloud.cover(on: on)),
                )
              else
                CsRow(
                  key: const Key('live.cloud.starting'),
                  icon: CsIconsFill.hourglass,
                  title: l.cloudRecordingStarting,
                  showChevron: false,
                ),
              _more(sheet, open, page),
            ],
          );
        }
        final plan = s.plan;
        if (s.ownPlan && plan != null) {
          final cents = plan.state == CameraPlanState.pending
              ? plan.pending?.priceCents ?? 0
              : plan.priceCents;
          final days = plan.askedStreams.fold(
            0,
            (most, st) => st.retentionDays > most ? st.retentionDays : most,
          );
          return CsGroup(
            children: [
              CsRow(
                key: const Key('live.cloud.plan'),
                icon: CsIconsFill.cloudArrowUp,
                title: cloudValue(l, s) ?? '',
                value: plan.state == CameraPlanState.ended || cents == 0
                    ? null
                    : l.cloudRecordingPerMonth(priceLabel(cents, locale)),
                subtitle: switch (plan.state) {
                  CameraPlanState.ended when plan.deleteAt != null =>
                    l.cloudRecordingClipsUntil(
                      shortDate(plan.deleteAt!, locale),
                    ),
                  _ when days > 0 => l.liveCloudKeeps(days),
                  _ => null,
                },
                showChevron: false,
              ),
              CsRow(
                key: const Key('live.sheet.more'),
                icon: CsIcons.sliders,
                title: l.liveCloudChange,
                onTap: () {
                  Navigator.of(sheet).pop();
                  unawaited(open(page));
                },
              ),
            ],
          );
        }
        return CsGroup(
          children: [
            CsRow(
              key: const Key('live.cloud.none'),
              icon: CsIconsFill.cloudSlash,
              title: l.liveCloudNone,
              showChevron: false,
            ),
            CsRow(
              key: const Key('live.sheet.more'),
              icon: CsIcons.sliders,
              title: l.liveCloudChoose,
              onTap: () {
                Navigator.of(sheet).pop();
                unawaited(open(page));
              },
            ),
          ],
        );
      },
    ),
  );
}

/// This camera's alerts for this phone: on or off, snooze, and the way to
/// its page.
Future<void> showCameraAlertsSheet(
  BuildContext context, {
  required Camera camera,
  required AlertsCubit alerts,
  required OpenPage open,
}) {
  final l = context.l10n;
  return showCsSheet<void>(
    context,
    title: l.alertsTitle,
    scrollable: true,
    builder: (sheet) => BlocBuilder<AlertsCubit, AlertsState>(
      bloc: alerts,
      builder: (context, s) {
        final t = context.cs;
        final page = AlertsPaths.camera(camera.id);
        final cam = s.camera(camera.id);
        if (s.loading && !s.known) {
          return CsSkeleton(height: 120, radius: t.radii.cardBr);
        }
        if (!s.known || cam == null) {
          return CsGroup(
            children: [
              CsRow(
                key: const Key('live.alerts.failure'),
                icon: CsIcons.bellSlash,
                title: s.failure == null
                    ? l.alertsNothingToPick
                    : failureText(l, s.failure),
                showChevron: false,
              ),
              _more(sheet, open, page),
            ],
          );
        }
        final mine = s.of(cam);
        final phoneOnly = phoneOnlyActive();
        final now = [for (final k in mine.on(s.modeNow)) k];
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // This phone says no to alerts at all: the page's own row.
            PhoneAlerts(
              builder: (context, access, openIt) => access == AlertAccess.off
                  ? Padding(
                      padding: const EdgeInsets.only(bottom: CsSpace.s16),
                      child: CsGroup(
                        children: [PhoneAlertsRow(on: false, onTap: openIt)],
                      ),
                    )
                  : const SizedBox.shrink(),
            ),
            CsGroup(
              children: [
                if (mine.kinds.isEmpty)
                  CsRow(
                    key: const Key('live.alerts.none'),
                    icon: CsIcons.bellSlash,
                    title: l.alertsNothingToPick,
                    showChevron: false,
                  )
                // An older hub can't say it in one tap: More settings can.
                else if (!s.settings.canSwitch(cam))
                  CsRow(
                    key: const Key('live.alerts.off'),
                    icon: CsIcons.bellSlash,
                    title: l.liveAlertsFromCamera,
                    value: l.camerasOff,
                    showChevron: false,
                  )
                else
                  CsSwitchRow(
                    key: const Key('live.alerts.on'),
                    icon: mine.anyOn ? CsIconsFill.bellRinging : CsIcons.bell,
                    title: l.liveAlertsFromCamera,
                    subtitle: mine.anyOn && now.isNotEmpty
                        ? alertKindsLine(l, now)
                        : PlatformCaps.current.desktop
                        ? l.alertsThisComputer
                        : l.alertsThisPhone,
                    value: mine.anyOn,
                    onChanged: (on) =>
                        unawaited(alerts.setCamera(camera.id, on: on)),
                  ),
                // The hub ends a snooze, so there is none in Phone only.
                if (s.settings.perMode && !phoneOnly && mine.anyOn)
                  AlertsSnooze(
                    until: s.snoozed(cam) ? mine.snoozedUntil : null,
                    now: s.now,
                    doorbell: mine.kinds.contains(Detection.visitor),
                    onPick: (howLong) =>
                        unawaited(alerts.snooze(camera.id, howLong)),
                  ),
                _more(sheet, open, page),
              ],
            ),
          ],
        );
      },
    ),
  );
}
