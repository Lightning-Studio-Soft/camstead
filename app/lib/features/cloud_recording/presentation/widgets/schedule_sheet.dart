import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

enum _Kind { hours, away, home }

/// When a scheduled stream records: hours on some days (one window; the
/// same start and end is the whole day), or while the hub is Away or Home.
/// Pops the new [RecordSchedule].
class ScheduleSheet extends StatefulWidget {
  const ScheduleSheet({this.initial, super.key});

  final RecordSchedule? initial;

  static const _nights = ScheduleWindow(
    days: Weekday.values,
    start: '22:00',
    end: '06:00',
  );

  @override
  State<ScheduleSheet> createState() => _ScheduleSheetState();
}

class _ScheduleSheetState extends State<ScheduleSheet> {
  late _Kind _kind = switch (widget.initial) {
    ModeSchedule(:final mode) => mode == HubMode.away ? _Kind.away : _Kind.home,
    _ => _Kind.hours,
  };
  late ScheduleWindow _window = switch (widget.initial) {
    HoursSchedule(:final rules) when rules.isNotEmpty => rules.first,
    _ => ScheduleSheet._nights,
  };

  bool get _valid => _kind != _Kind.hours || _window.days.isNotEmpty;

  void _toggle(Weekday d) {
    final days = {..._window.days};
    if (!days.remove(d)) days.add(d);
    setState(
      () => _window = _window.copyWith(
        days: Weekday.values.where(days.contains).toList(),
      ),
    );
  }

  Future<void> _pick({required bool start}) async {
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? _window.start : _window.end),
    );
    if (picked == null || !mounted) return;
    setState(
      () => _window = start
          ? _window.copyWith(start: formatHm(picked))
          : _window.copyWith(end: formatHm(picked)),
    );
  }

  RecordSchedule get _result => switch (_kind) {
    _Kind.hours => HoursSchedule([_window]),
    _Kind.away => const ModeSchedule(HubMode.away),
    _Kind.home => const ModeSchedule(HubMode.home),
  };

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final end = hmLabel(_window.end, locale);
    final overnight = _window.end.compareTo(_window.start) < 0;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSegmented<_Kind>(
          key: const Key('cloudRecording.schedule.kind'),
          segments: [
            CsSegment(
              value: _Kind.hours,
              label: l.cloudRecordingHours,
              icon: CsIconsFill.clock,
              key: const Key('cloudRecording.schedule.hours'),
            ),
            CsSegment(
              value: _Kind.away,
              label: l.modeAway,
              icon: CsIconsFill.shieldCheck,
              key: const Key('cloudRecording.schedule.away'),
            ),
            CsSegment(
              value: _Kind.home,
              label: l.modeHome,
              icon: CsIconsFill.house,
              key: const Key('cloudRecording.schedule.home'),
            ),
          ],
          selected: _kind,
          onChanged: (k) => setState(() => _kind = k),
        ),
        if (_kind == _Kind.hours) ...[
          const SizedBox(height: CsSpace.s20),
          Text(l.settingsHomeAwayDays, style: t.text.caption),
          const SizedBox(height: CsSpace.s8),
          Wrap(
            spacing: CsSpace.s8,
            runSpacing: CsSpace.s8,
            children: [
              for (final d in Weekday.values)
                CsChip(
                  key: Key('cloudRecording.schedule.day.${d.name}'),
                  label: weekdayShort(d, locale),
                  selected: _window.days.contains(d),
                  onTap: () => _toggle(d),
                ),
            ],
          ),
          const SizedBox(height: CsSpace.s20),
          CsGroup(
            children: [
              CsSwitchRow(
                key: const Key('cloudRecording.schedule.allDay'),
                icon: CsIconsFill.sun,
                title: l.cloudRecordingAllDay,
                value: _window.allDay,
                onChanged: (on) => setState(
                  () => _window = on
                      ? _window.copyWith(start: '00:00', end: '00:00')
                      : _window.copyWith(start: '22:00', end: '06:00'),
                ),
              ),
              if (!_window.allDay) ...[
                CsRow(
                  key: const Key('cloudRecording.schedule.start'),
                  icon: CsIconsFill.clock,
                  title: l.settingsHomeAwayStarts,
                  value: hmLabel(_window.start, locale),
                  onTap: () => unawaited(_pick(start: true)),
                ),
                CsRow(
                  key: const Key('cloudRecording.schedule.end'),
                  icon: CsIconsFill.clockCountdown,
                  title: l.settingsHomeAwayEnds,
                  value: overnight ? l.settingsHomeAwayNextDay(end) : end,
                  onTap: () => unawaited(_pick(start: false)),
                ),
              ],
            ],
          ),
        ],
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('cloudRecording.schedule.save'),
          label: l.commonSave,
          onPressed: _valid ? () => Navigator.of(context).pop(_result) : null,
        ),
      ],
    );
  }
}
