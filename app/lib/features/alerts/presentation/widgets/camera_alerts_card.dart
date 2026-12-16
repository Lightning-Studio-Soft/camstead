import 'dart:typed_data';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/alerts/presentation/widgets/alert_words.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// A camera on Settings → Alerts: its latest picture and name, and a line
/// for Home and one for Away naming what alerts then. The line of the mode
/// the home is in stands out.
class CameraAlertsCard extends StatelessWidget {
  const CameraAlertsCard({
    required this.camera,
    required this.alerts,
    required this.mode,
    required this.now,
    required this.onTap,
    this.picture,
    this.awayOnly = false,
    super.key,
  });

  final Camera camera;
  final CameraAlerts alerts;
  final HubMode mode;
  final DateTime now;
  final Uint8List? picture;

  /// Phone only: alerts come only in Away.
  final bool awayOnly;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final snoozed = alerts.snoozedAt(now);
    final modes = [if (!awayOnly) HubMode.home, HubMode.away];
    String name(HubMode m) => m == HubMode.home ? l.alertsHome : l.alertsAway;
    String kinds(HubMode m) => alertKindsLine(l, alerts.on(m));
    final until = snoozed
        ? l.alertsSnoozedUntil(untilLabel(alerts.snoozedUntil!, now, locale))
        : null;
    return CsCard(
      onTap: onTap,
      semanticsLabel: [
        camera.name,
        ?until,
        if (alerts.kinds.isEmpty)
          l.alertsNothingToPick
        else
          for (final m in modes) '${name(m)}: ${kinds(m)}',
      ].join(', '),
      padding: const EdgeInsets.all(CsSpace.s12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              _Picture(bytes: picture),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      camera.name,
                      style: t.text.headline,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                    ),
                    if (alerts.kinds.isEmpty)
                      Text(l.alertsNothingToPick, style: t.text.caption)
                    else if (until != null)
                      Padding(
                        padding: const EdgeInsets.only(top: CsSpace.s2),
                        child: Row(
                          children: [
                            Icon(CsIconsFill.bellZ, size: 16, color: c.primary),
                            const SizedBox(width: CsSpace.s4),
                            Expanded(
                              child: Text(
                                until,
                                style: t.text.caption.copyWith(color: c.ink),
                              ),
                            ),
                          ],
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(width: CsSpace.s4),
              Icon(CsIcons.caretRight, size: 18, color: c.inkMuted),
            ],
          ),
          if (alerts.kinds.isNotEmpty) const SizedBox(height: CsSpace.s8),
          if (alerts.kinds.isNotEmpty)
            for (final m in modes)
              _ModeLine(
                key: Key('alerts.line.${camera.id}.${m.name}'),
                mode: m,
                label: name(m),
                kinds: kinds(m),
                alerts: alerts.on(m).isNotEmpty,
                current: m == mode,
                dimmed: snoozed,
              ),
        ],
      ),
    );
  }
}

class _Picture extends StatelessWidget {
  const _Picture({required this.bytes});
  final Uint8List? bytes;

  static const double _width = 80;
  static const double _height = 52;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final blank = ColoredBox(
      key: const ValueKey('none'),
      color: c.primaryContainer,
      child: Center(
        child: Icon(
          CsIconsFill.videoCamera,
          size: 22,
          color: c.onPrimaryContainer,
        ),
      ),
    );
    return ClipRRect(
      borderRadius: t.radii.xsBr * 1.4,
      child: SizedBox(
        width: _width,
        height: _height,
        child: AnimatedSwitcher(
          duration: CsMotion.of(context, CsMotion.base),
          layoutBuilder: (now, before) =>
              Stack(fit: StackFit.expand, children: [...before, ?now]),
          child: bytes == null
              ? blank
              : Image.memory(
                  bytes!,
                  key: const ValueKey('picture'),
                  fit: BoxFit.cover,
                  gaplessPlayback: true,
                  excludeFromSemantics: true,
                  errorBuilder: (_, _, _) => blank,
                ),
        ),
      ),
    );
  }
}

class _ModeLine extends StatelessWidget {
  const _ModeLine({
    required this.mode,
    required this.label,
    required this.kinds,
    required this.alerts,
    required this.current,
    required this.dimmed,
    super.key,
  });

  final HubMode mode;
  final String label;
  final String kinds;

  /// Something alerts then: only such a line wears the colour now, so the
  /// cameras that would alert are the ones the eye finds.
  final bool alerts;
  final bool current;

  /// Snoozed: what it will alert about, not now.
  final bool dimmed;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final scale = MediaQuery.textScalerOf(context).scale(16) / 16;
    final fg = !current
        ? c.inkMuted
        : alerts
        ? c.onPrimaryContainer
        : c.ink;
    final home = mode == HubMode.home;
    final what = Text(kinds, style: t.text.body.copyWith(color: fg));
    final word = Text(label, style: t.text.label.copyWith(color: fg));
    final line = AnimatedContainer(
      duration: CsMotion.of(context, CsMotion.base),
      padding: const EdgeInsets.symmetric(
        horizontal: CsSpace.s12,
        vertical: CsSpace.s8,
      ),
      decoration: BoxDecoration(
        color: (alerts ? c.primaryContainer : c.surface).withValues(
          alpha: current ? 1 : 0,
        ),
        borderRadius: t.radii.xsBr * 1.4,
      ),
      child: Row(
        crossAxisAlignment: scale > 1.5
            ? CrossAxisAlignment.start
            : CrossAxisAlignment.center,
        children: [
          Icon(
            switch ((home, current)) {
              (true, true) => CsIconsFill.house,
              (true, false) => CsIcons.house,
              (false, true) => CsIconsFill.shieldCheck,
              (false, false) => CsIcons.shield,
            },
            size: 20,
            color: fg,
          ),
          const SizedBox(width: CsSpace.s8),
          // Large text: the kinds go under the word.
          if (scale > 1.5)
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [word, what],
              ),
            )
          else ...[
            SizedBox(width: 48 * scale, child: word),
            const SizedBox(width: CsSpace.s4),
            Expanded(child: what),
          ],
        ],
      ),
    );
    return dimmed ? Opacity(opacity: CsOpacity.dimmed, child: line) : line;
  }
}
