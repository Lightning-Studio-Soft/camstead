import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/widgets/alert_words.dart';
import 'package:camstead/features/alerts/presentation/widgets/alerts_snooze.dart';
import 'package:camstead/features/alerts/presentation/widgets/phone_alerts.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// A camera's alerts opened from anywhere but Settings → Alerts: live view,
/// its settings, an event, a notification.
class CameraAlertsScreen extends StatelessWidget {
  const CameraAlertsScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<AlertsCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: CameraAlertsView(cameraId: cameraId),
    ),
  );
}

/// What one camera alerts this phone about, at Home and in Away: a tick
/// each, saved at once. Under it, Snooze and Use on all cameras.
class CameraAlertsView extends StatelessWidget {
  const CameraAlertsView({required this.cameraId, this.phoneOnly, super.key});

  final String cameraId;

  /// Phone only: alerts come only in Away, so there's one column, and no
  /// snooze (no hub runs to end it). Null: [phoneOnlyActive].
  final bool? phoneOnly;

  Future<void> _useOnAll(BuildContext context, int others) async {
    final l = context.l10n;
    final cubit = context.read<AlertsCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.alertsUseOnAllTitle,
      helper: l.alertsUseOnAllHelper(others),
      confirmLabel: l.alertsUseOnAllConfirm,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('alerts.useOnAll.confirm'),
      destructive: false,
    );
    if (ok) await cubit.useOnAll(cameraId);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AlertsCubit>();
    final phoneOnly = this.phoneOnly ?? phoneOnlyActive();
    return BlocConsumer<AlertsCubit, AlertsState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        AlertsEffect.failed => showFailure(context, s.failure),
        AlertsEffect.copied => CsToast.show(
          context,
          l.alertsUsedOnAll(s.cameras.length - 1),
          kind: CsToastKind.success,
        ),
        null => null,
      },
      builder: (context, s) {
        final camera = s.camera(cameraId);
        return Scaffold(
          appBar: CsAppBar(
            title: Text(
              camera == null ? l.alertsTitle : l.alertsCameraTitle(camera.name),
            ),
          ),
          body: ListView(
            key: const Key('alerts.cameraPage'),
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
              PhoneAlerts(
                builder: (context, access, open) => access == AlertAccess.off
                    ? Padding(
                        padding: const EdgeInsets.only(bottom: CsSpace.s16),
                        child: CsGroup(
                          children: [PhoneAlertsRow(on: false, onTap: open)],
                        ),
                      )
                    : const SizedBox.shrink(),
              ),
              if (s.loading)
                CsSkeleton(height: 360, radius: t.radii.cardBr)
              else if (camera == null)
                CsEmptyState.empty(
                  icon: CsIconsFill.videoCamera,
                  title: l.alertsNoCameras,
                )
              else if (s.of(camera).kinds.isEmpty)
                CsEmptyState.empty(
                  icon: CsIcons.bellSlash,
                  title: l.alertsNothingToPick,
                )
              else ...[
                CsEntrance(
                  child: _Grid(
                    alerts: s.of(camera),
                    mode: s.modeNow,
                    phoneOnly: phoneOnly,
                    onChanged: (kind, mode, {required on}) =>
                        unawaited(cubit.setKind(cameraId, kind, mode, on: on)),
                  ),
                ),
                if (phoneOnly)
                  CsFootnote(l.alertsPhoneOnly)
                else if (!s.settings.perMode)
                  CsFootnote(l.alertsOldHub),
                if (s.settings.perMode && !phoneOnly) ...[
                  const SizedBox(height: CsSpace.s16),
                  CsEntrance(
                    index: 1,
                    child: CsGroup(
                      children: [
                        AlertsSnooze(
                          until: s.snoozed(camera)
                              ? s.of(camera).snoozedUntil
                              : null,
                          now: s.now,
                          doorbell: s
                              .of(camera)
                              .kinds
                              .contains(Detection.visitor),
                          onPick: (howLong) =>
                              unawaited(cubit.snooze(cameraId, howLong)),
                        ),
                      ],
                    ),
                  ),
                ],
                if (s.cameras.length > 1) ...[
                  const SizedBox(height: CsSpace.s16),
                  CsEntrance(
                    index: 2,
                    child: CsGroup(
                      children: [
                        CsRow(
                          key: const Key('alerts.useOnAll'),
                          icon: CsIcons.copySimple,
                          title: l.alertsUseOnAll,
                          showChevron: false,
                          onTap: () => unawaited(
                            _useOnAll(context, s.cameras.length - 1),
                          ),
                        ),
                      ],
                    ),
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

class _Grid extends StatelessWidget {
  const _Grid({
    required this.alerts,
    required this.mode,
    required this.phoneOnly,
    required this.onChanged,
  });

  final CameraAlerts alerts;
  final HubMode mode;
  final bool phoneOnly;
  final void Function(String kind, HubMode mode, {required bool on}) onChanged;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final modes = [if (!phoneOnly) HubMode.home, HubMode.away];
    return CsTickGrid(
      title: l.alertsAbout,
      columns: [
        for (final m in modes)
          CsTickColumn(
            title: m == HubMode.home ? l.alertsHome : l.alertsAway,
            icon: m == HubMode.home ? CsIcons.house : CsIcons.shield,
            activeIcon: m == HubMode.home
                ? CsIconsFill.house
                : CsIconsFill.shieldCheck,
            badge: m == mode ? l.alertsNow : null,
          ),
      ],
      lines: [
        for (final k in alerts.kinds)
          CsTickLine(
            id: k,
            title: alertKindLabel(l, k),
            icon: k == Detection.visitor
                ? CsIconsFill.bellRinging
                : detectionIcon(k),
            ticks: [for (final m in modes) alerts.alerts(k, m)],
          ),
      ],
      onChanged: (id, column, {required on}) =>
          onChanged(id, modes[column], on: on),
    );
  }
}
