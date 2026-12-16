import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/alerts/presentation/widgets/alert_words.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Snooze and how long, or until when and End.
class AlertsSnooze extends StatelessWidget {
  const AlertsSnooze({
    required this.until,
    required this.now,
    required this.doorbell,
    required this.onPick,
    super.key,
  });

  final DateTime? until;
  final DateTime now;
  final bool doorbell;
  final ValueChanged<SnoozeFor?> onPick;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final helper = doorbell ? l.alertsSnoozeRings : l.alertsSnoozeHelper;
    if (until case final until?) {
      return CsRow(
        key: const Key('alerts.snoozed'),
        icon: CsIconsFill.bellZ,
        title: l.alertsSnoozedUntil(untilLabel(until, now, locale)),
        subtitle: helper,
        trailing: CsButton.ghost(
          key: const Key('alerts.snooze.end'),
          label: l.alertsSnoozeEnd,
          onPressed: () => onPick(null),
        ),
      );
    }
    String label(SnoozeFor f) => switch (f) {
      SnoozeFor.halfHour => l.alertsSnoozeHalfHour,
      SnoozeFor.hour => l.alertsSnoozeHour,
      SnoozeFor.fourHours => l.alertsSnoozeFourHours,
      SnoozeFor.morning => l.alertsSnoozeMorning,
    };
    Widget chip(SnoozeFor f) => CsChip(
      key: Key('alerts.snooze.${f.name}'),
      label: label(f),
      onTap: () => onPick(f),
    );
    // Two by two, in line with each other; large text takes what it needs.
    final large = MediaQuery.textScalerOf(context).scale(16) / 16 > 1.5;
    const pairs = [
      (SnoozeFor.halfHour, SnoozeFor.hour),
      (SnoozeFor.fourHours, SnoozeFor.morning),
    ];
    return Column(
      key: const Key('alerts.snooze'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsRow(icon: CsIconsFill.bellZ, title: l.alertsSnooze, subtitle: helper),
        Padding(
          padding: const EdgeInsets.fromLTRB(
            CsSpace.s16,
            0,
            CsSpace.s16,
            CsSpace.s16,
          ),
          child: large
              ? Wrap(
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [for (final f in SnoozeFor.values) chip(f)],
                )
              : Column(
                  children: [
                    for (final (i, (a, b)) in pairs.indexed) ...[
                      if (i > 0) const SizedBox(height: CsSpace.s8),
                      Row(
                        children: [
                          Expanded(child: chip(a)),
                          const SizedBox(width: CsSpace.s8),
                          Expanded(child: chip(b)),
                        ],
                      ),
                    ],
                  ],
                ),
        ),
      ],
    );
  }
}
