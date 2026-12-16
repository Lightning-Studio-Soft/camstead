import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:intl/intl.dart';

/// A week of hours as the camera keeps it: 7 rows (Sunday first) of 24
/// cells, [weekHours] characters of `0` and `1`. A finger paints: the cell
/// it lands on decides whether the stroke switches hours on or off.
class WeekGrid extends StatefulWidget {
  const WeekGrid({required this.hours, this.onChanged, super.key});

  final String hours;

  /// Null: shown, not changeable.
  final ValueChanged<String>? onChanged;

  @override
  State<WeekGrid> createState() => _WeekGridState();
}

class _WeekGridState extends State<WeekGrid> {
  /// What the current stroke paints.
  bool? _paint;

  int? _cell(Offset p, Size size) {
    if (size.isEmpty) return null;
    final col = (p.dx / size.width * 24).floor();
    final row = (p.dy / size.height * 7).floor();
    if (col < 0 || col > 23 || row < 0 || row > 6) return null;
    return row * 24 + col;
  }

  /// The hours as painted so far: a stroke's events can come faster than
  /// the parent rebuilds.
  late String _hours = widget.hours;

  /// Where the stroke was last.
  Offset? _last;

  @override
  void didUpdateWidget(WeekGrid old) {
    super.didUpdateWidget(old);
    if (widget.hours != old.hours) _hours = widget.hours;
  }

  void _touch(Offset p, Size size) {
    final onChanged = widget.onChanged;
    if (onChanged == null || size.isEmpty) return;
    final from = _last ?? p;
    _last = p;
    // Every cell along the stroke, not only where the events landed.
    final steps = ((p - from).distance / (size.width / 24 / 3)).ceil().clamp(
      1,
      400,
    );
    var hours = _hours;
    for (var s = 0; s <= steps; s++) {
      final i = _cell(Offset.lerp(from, p, s / steps)!, size);
      if (i == null) continue;
      _paint ??= hours[i] != '1';
      final want = _paint! ? '1' : '0';
      if (hours[i] != want) hours = hours.replaceRange(i, i + 1, want);
    }
    if (hours == _hours) return;
    _hours = hours;
    onChanged(hours);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final locale = Localizations.localeOf(context).toString();
    final days = [
      for (var d = 0; d < 7; d++)
        DateFormat.E(locale).format(DateTime(2023, 12, 31 + d)),
    ];
    final label = t.text.caption;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            // Over the hour labels.
            Text(' ', style: label),
            for (final d in days)
              SizedBox(
                height: 28,
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: Text(d, style: label),
                ),
              ),
          ],
        ),
        const SizedBox(width: CsSpace.s8),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  for (final h in [0, 6, 12, 18])
                    Expanded(child: Text('$h', style: label)),
                ],
              ),
              SizedBox(
                height: 28 * 7,
                child: LayoutBuilder(
                  builder: (context, box) {
                    final size = box.biggest;
                    final paint = CustomPaint(
                      size: size,
                      painter: _WeekPainter(
                        hours: widget.hours,
                        on: t.colors.primary,
                        off: t.colors.line,
                        line: t.colors.surfaceRaised,
                      ),
                    );
                    if (widget.onChanged == null) return paint;
                    return RawGestureDetector(
                      key: const Key('siren.week.grid'),
                      gestures: {
                        EagerPan:
                            GestureRecognizerFactoryWithHandlers<EagerPan>(
                              EagerPan.new,
                              (r) => r
                                ..onDown = ((d) {
                                  _paint = null;
                                  _last = null;
                                  _touch(d.localPosition, size);
                                })
                                ..onUpdate = ((d) =>
                                    _touch(d.localPosition, size))
                                ..onEnd = ((_) => _paint = _last = null)
                                ..onCancel = (() => _paint = _last = null),
                            ),
                      },
                      child: paint,
                    );
                  },
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _WeekPainter extends CustomPainter {
  _WeekPainter({
    required this.hours,
    required this.on,
    required this.off,
    required this.line,
  });

  final String hours;
  final Color on;
  final Color off;
  final Color line;

  @override
  void paint(Canvas canvas, Size size) {
    final cw = size.width / 24;
    final ch = size.height / 7;
    final onPaint = Paint()..color = on;
    final offPaint = Paint()..color = off;
    for (var i = 0; i < hours.length && i < weekHours; i++) {
      final r = Rect.fromLTWH((i % 24) * cw, (i ~/ 24) * ch, cw, ch);
      canvas.drawRect(r.deflate(0.75), hours[i] == '1' ? onPaint : offPaint);
    }
    // A stronger line every six hours, so a time is easy to find.
    final grid = Paint()
      ..color = line
      ..strokeWidth = 2;
    for (var c = 6; c < 24; c += 6) {
      canvas.drawLine(Offset(c * cw, 0), Offset(c * cw, size.height), grid);
    }
  }

  @override
  bool shouldRepaint(_WeekPainter old) =>
      old.hours != hours || old.on != on || old.off != off || old.line != line;
}

/// One detection's schedule in a sheet: the week, All and None, Save.
class WeekForm extends StatefulWidget {
  const WeekForm({required this.initial, super.key});
  final String initial;

  @override
  State<WeekForm> createState() => _WeekFormState();
}

class _WeekFormState extends State<WeekForm> {
  late String _hours = widget.initial;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(l.sirenScheduleHelper, style: t.text.caption),
        const SizedBox(height: CsSpace.s12),
        WeekGrid(hours: _hours, onChanged: (h) => setState(() => _hours = h)),
        const SizedBox(height: CsSpace.s16),
        ButtonPair(
          first: CsButton.secondary(
            key: const Key('siren.week.all'),
            label: l.sirenScheduleAll,
            onPressed: () => setState(() => _hours = '1' * weekHours),
          ),
          second: CsButton.secondary(
            key: const Key('siren.week.none'),
            label: l.sirenScheduleNone,
            onPressed: () => setState(() => _hours = '0' * weekHours),
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        CsButton(
          key: const Key('siren.week.save'),
          label: l.commonSave,
          onPressed: () => Navigator.of(context).pop(_hours),
        ),
      ],
    );
  }
}
