import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

sealed class RuleSheetResult {
  const RuleSheetResult();
}

final class RuleSaved extends RuleSheetResult {
  const RuleSaved(this.rule);
  final ScheduleRule rule;
}

final class RuleDeleted extends RuleSheetResult {
  const RuleDeleted();
}

/// A schedule rule: the mode, its days and its hours.
class RuleSheet extends StatefulWidget {
  const RuleSheet({this.initial, this.canDelete = false, super.key});

  final ScheduleRule? initial;
  final bool canDelete;

  /// A new rule: weekday working hours, away.
  static const fresh = ScheduleRule(
    days: [Weekday.mon, Weekday.tue, Weekday.wed, Weekday.thu, Weekday.fri],
    start: '09:00',
    end: '17:00',
    mode: HubMode.away,
  );

  @override
  State<RuleSheet> createState() => _RuleSheetState();
}

class _RuleSheetState extends State<RuleSheet> {
  late ScheduleRule _rule = widget.initial ?? RuleSheet.fresh;

  bool get _valid => _rule.days.isNotEmpty && _rule.start != _rule.end;

  void _toggle(Weekday d) {
    final days = {..._rule.days};
    if (!days.remove(d)) days.add(d);
    setState(
      () => _rule = _rule.copyWith(
        days: Weekday.values.where(days.contains).toList(),
      ),
    );
  }

  Future<void> _pick({required bool start}) async {
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? _rule.start : _rule.end),
    );
    if (picked == null || !mounted) return;
    setState(
      () => _rule = start
          ? _rule.copyWith(start: formatHm(picked))
          : _rule.copyWith(end: formatHm(picked)),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final end = hmLabel(_rule.end, locale);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(l.settingsHomeAwaySwitchTo, style: t.text.caption),
        const SizedBox(height: CsSpace.s8),
        CsSegmented<HubMode>(
          key: const Key('rule.mode'),
          segments: [
            CsSegment(
              value: HubMode.home,
              label: l.modeHome,
              icon: CsIconsFill.house,
              key: const Key('rule.mode.home'),
            ),
            CsSegment(
              value: HubMode.away,
              label: l.modeAway,
              icon: CsIconsFill.shieldCheck,
              key: const Key('rule.mode.away'),
            ),
          ],
          selected: _rule.mode,
          onChanged: (m) => setState(() => _rule = _rule.copyWith(mode: m)),
        ),
        const SizedBox(height: CsSpace.s20),
        Text(l.settingsHomeAwayDays, style: t.text.caption),
        const SizedBox(height: CsSpace.s8),
        Wrap(
          spacing: CsSpace.s8,
          runSpacing: CsSpace.s8,
          children: [
            for (final d in Weekday.values)
              CsChip(
                key: Key('rule.day.${d.name}'),
                label: weekdayShort(d, locale),
                selected: _rule.days.contains(d),
                onTap: () => _toggle(d),
              ),
          ],
        ),
        const SizedBox(height: CsSpace.s20),
        CsGroup(
          children: [
            CsRow(
              key: const Key('rule.start'),
              icon: CsIconsFill.clock,
              title: l.settingsHomeAwayStarts,
              value: hmLabel(_rule.start, locale),
              onTap: () => unawaited(_pick(start: true)),
            ),
            CsRow(
              key: const Key('rule.end'),
              icon: CsIconsFill.clockCountdown,
              title: l.settingsHomeAwayEnds,
              value: overnight(_rule) ? l.settingsHomeAwayNextDay(end) : end,
              onTap: () => unawaited(_pick(start: false)),
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('rule.save'),
          label: l.commonSave,
          onPressed: _valid
              ? () => Navigator.of(context).pop(RuleSaved(_rule))
              : null,
        ),
        if (widget.canDelete) ...[
          const SizedBox(height: CsSpace.s8),
          CsButton.ghost(
            key: const Key('rule.delete'),
            label: l.settingsHomeAwayDeleteRule,
            onPressed: () => Navigator.of(context).pop(const RuleDeleted()),
          ),
        ],
      ],
    );
  }
}
