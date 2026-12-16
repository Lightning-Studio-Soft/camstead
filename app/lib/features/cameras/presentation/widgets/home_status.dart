import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// What the home's status line says (2026-12-04, design §3.1).
enum HomeStatusKind {
  /// Cameras that don't answer: said first.
  offline,

  /// This phone or computer doesn't allow notifications: says so (not
  /// "Alerts off", the Home card's words for the home's mode) and "Turn
  /// on" fixes it.
  deviceOff,

  /// No camera alerts in the home's mode: "Turn on".
  alertsOff,

  /// "3 cameras watching · Alerts on".
  watching,
}

/// The facts behind the line and the What's on sheet.
class HomeStatus {
  const HomeStatus({
    required this.cameras,
    required this.mode,
    required this.controls,
    required this.access,
    required this.awayReady,
    this.alerting,
  });

  final List<Camera> cameras;
  final HubMode? mode;

  /// May switch Home/Away (else only the phone's permission counts).
  final bool controls;
  final AlertAccess access;

  /// The hub is reachable away from home; null while unknown.
  final bool? awayReady;

  /// How many cameras would alert this phone right now (its ticks for the
  /// mode, snoozes); null while unknown: then Away alerts and Home doesn't.
  final int? alerting;

  int get offline =>
      cameras.where((c) => c.status == CameraStatus.offline).length;
  int get watching => cameras.length - offline;
  bool get phoneAllows => access != AlertAccess.off;
  bool get alertsOn =>
      phoneAllows &&
      switch (alerting) {
        final n? => n > 0,
        null => !controls || mode == HubMode.away,
      };

  HomeStatusKind get kind => offline > 0
      ? HomeStatusKind.offline
      : !phoneAllows
      ? HomeStatusKind.deviceOff
      : !alertsOn
      ? HomeStatusKind.alertsOff
      : HomeStatusKind.watching;
}

/// One line under the home's title that says how things stand. A tap opens
/// "What's on"; with alerts off, "Turn on" explains and turns them on.
class HomeStatusLine extends StatelessWidget {
  const HomeStatusLine({
    required this.status,
    required this.onOpen,
    this.onTurnOn,
    super.key,
  });

  final HomeStatus status;
  final VoidCallback onOpen;

  /// Null hides "Turn on" (someone who can't change it).
  final VoidCallback? onTurnOn;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final kind = status.kind;
    final (dot, text) = switch (kind) {
      HomeStatusKind.offline => (
        c.warning,
        l.camerasStatusOffline(status.offline),
      ),
      HomeStatusKind.deviceOff => (
        c.inkMuted,
        PlatformCaps.current.desktop
            ? l.camerasStatusDeviceOffComputer
            : l.camerasStatusDeviceOff,
      ),
      HomeStatusKind.alertsOff => (
        c.inkMuted,
        '${l.camerasStatusWatching(status.watching)} · ${l.modeHomeHelper}',
      ),
      HomeStatusKind.watching => (
        c.success,
        '${l.camerasStatusWatching(status.watching)} · ${l.modeAwayHelper}',
      ),
    };
    return Row(
      children: [
        Flexible(
          child: CsPressable(
            key: const Key('cameras.status'),
            onTap: onOpen,
            pressedScale: 0.98,
            haptic: CsPressHaptic.selection,
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: CsSpace.s6),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  AnimatedContainer(
                    duration: CsMotion.of(context, CsMotion.base),
                    width: 8,
                    height: 8,
                    decoration: BoxDecoration(
                      color: dot,
                      shape: BoxShape.circle,
                    ),
                  ),
                  const SizedBox(width: CsSpace.s8),
                  Flexible(
                    child: AnimatedSwitcher(
                      duration: CsMotion.of(context, CsMotion.base),
                      child: Text(
                        text,
                        key: ValueKey(text),
                        style: t.text.body.copyWith(color: c.ink),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
        if (kind != HomeStatusKind.offline &&
            kind != HomeStatusKind.watching &&
            onTurnOn != null) ...[
          const SizedBox(width: CsSpace.s4),
          CsButton.ghost(
            key: const Key('cameras.status.turnOn'),
            label: l.camerasStatusTurnOn,
            onPressed: onTurnOn,
          ),
        ],
      ],
    );
  }
}

/// "What's on": the cameras, alerts and away from home, each with its
/// state. Alerts always opens their page (or what allows them here); the
/// away row, only while it's off.
Future<void> showWhatsOn(
  BuildContext context, {
  required HomeStatus status,
  VoidCallback? onAlerts,
  VoidCallback? onAway,
}) {
  final l = context.l10n;
  final alerts = status.alertsOn
      ? l.camerasWhatsOnOn
      : !status.phoneAllows
      ? (PlatformCaps.current.desktop
            ? l.camerasWhatsOnComputerOff
            : l.camerasWhatsOnPhoneOff)
      : l.camerasWhatsOnOff;
  return showCsSheet<void>(
    context,
    title: l.camerasWhatsOn,
    builder: (ctx) {
      void then(VoidCallback? f) {
        if (f == null) return;
        Navigator.of(ctx).pop();
        f();
      }

      return CsGroup(
        key: const Key('whatsOn'),
        children: [
          CsRow(
            key: const Key('whatsOn.cameras'),
            icon: CsIconsFill.videoCamera,
            title: l.camerasWhatsOnCameras,
            value: status.offline > 0
                ? l.camerasStatusOffline(status.offline)
                : l.camerasWhatsOnAllOnline(status.watching),
            showChevron: false,
          ),
          CsRow(
            key: const Key('whatsOn.alerts'),
            icon: status.alertsOn ? CsIconsFill.bellRinging : CsIcons.bellSlash,
            title: l.camerasWhatsOnAlerts,
            value: alerts,
            showChevron: onAlerts != null,
            onTap: onAlerts == null ? null : () => then(onAlerts),
          ),
          if (status.awayReady case final ready?)
            CsRow(
              key: const Key('whatsOn.away'),
              icon: CsIconsFill.globe,
              title: l.camerasWhatsOnAway,
              value: ready ? l.camerasWhatsOnOn : l.camerasWhatsOnOff,
              showChevron: !ready && onAway != null,
              onTap: ready || onAway == null ? null : () => then(onAway),
            ),
        ],
      );
    },
  );
}

/// The demo says so, and invites to start for real (design §3.12).
class DemoBanner extends StatelessWidget {
  const DemoBanner({required this.onSetUp, super.key});
  final VoidCallback onSetUp;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Container(
      key: const Key('cameras.demo'),
      padding: const EdgeInsetsDirectional.fromSTEB(
        CsSpace.s12,
        CsSpace.s4,
        CsSpace.s4,
        CsSpace.s4,
      ),
      decoration: BoxDecoration(
        color: t.colors.primaryContainer,
        borderRadius: t.radii.pillBr,
      ),
      child: Row(
        children: [
          Icon(
            CsIconsFill.sparkle,
            size: 18,
            color: t.colors.onPrimaryContainer,
          ),
          const SizedBox(width: CsSpace.s8),
          Expanded(
            child: Text(
              l.camerasDemoBanner,
              style: t.text.label.copyWith(color: t.colors.onPrimaryContainer),
            ),
          ),
          CsButton(
            key: const Key('cameras.demo.setUp'),
            label: l.camerasDemoSetUp,
            size: CsButtonSize.compact,
            expand: false,
            onPressed: onSetUp,
          ),
        ],
      ),
    );
  }
}
