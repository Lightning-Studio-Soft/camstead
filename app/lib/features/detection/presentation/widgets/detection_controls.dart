import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// A titled slider over a camera-reported range, as a row of a [CsGroup].
/// It follows the finger locally and reports once, when it's let go.
class LevelSlider extends StatefulWidget {
  const LevelSlider({
    required this.title,
    required this.level,
    required this.label,
    required this.onChanged,
    this.icon,
    super.key,
  });

  final String title;
  final DetectionLevel level;
  final String Function(int value) label;

  /// Null: shown, not changeable.
  final ValueChanged<int>? onChanged;
  final IconData? icon;

  @override
  State<LevelSlider> createState() => _LevelSliderState();
}

class _LevelSliderState extends State<LevelSlider> {
  double? _dragging;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = widget.level;
    final value = (_dragging ?? l.value.toDouble()).clamp(
      l.min.toDouble(),
      l.max.toDouble(),
    );
    final shown = value.round();
    final c = t.colors;
    // Laid out like a CsRow: the tinted icon, then the title and value,
    // with the slider under them.
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        CsSpace.s16,
        CsSpace.s12,
        CsSpace.s16,
        CsSpace.s4,
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (widget.icon != null) ...[
            Container(
              width: 34,
              height: 34,
              decoration: BoxDecoration(
                color: c.primaryContainer,
                borderRadius: t.radii.xsBr * 1.4,
              ),
              child: Icon(widget.icon, size: 19, color: c.onPrimaryContainer),
            ),
            const SizedBox(width: CsSpace.s16 - 2),
          ],
          Expanded(child: _column(context, value, shown)),
        ],
      ),
    );
  }

  Widget _column(BuildContext context, double value, int shown) {
    final t = context.cs;
    final l = widget.level;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 34),
          child: Row(
            children: [
              Expanded(child: Text(widget.title, style: t.text.body)),
              Text(
                widget.label(shown),
                style: t.text.body.copyWith(color: t.colors.inkMuted),
              ),
            ],
          ),
        ),
        Slider(
          value: value,
          min: l.min.toDouble(),
          max: l.max.toDouble(),
          divisions: l.max > l.min ? l.max - l.min : null,
          label: widget.label(shown),
          semanticFormatterCallback: (v) => widget.label(v.round()),
          onChanged: widget.onChanged == null || l.max <= l.min
              ? null
              : (v) => setState(() => _dragging = v),
          onChangeEnd: widget.onChanged == null
              ? null
              : (v) {
                  setState(() => _dragging = null);
                  widget.onChanged!(v.round());
                },
        ),
      ],
    );
  }
}

/// The smallest and largest objects that count: a width and a height
/// range, in percent of the picture. Resolves with the new size.
Future<TargetSize?> showTargetSizeSheet(
  BuildContext context,
  TargetSize current,
) => showCsSheet<TargetSize>(
  context,
  title: context.l10n.detectionSize,
  scrollable: true,
  builder: (_) => TargetSizeForm(initial: current),
);

class TargetSizeForm extends StatefulWidget {
  const TargetSizeForm({required this.initial, super.key});
  final TargetSize initial;

  @override
  State<TargetSizeForm> createState() => _TargetSizeFormState();
}

class _TargetSizeFormState extends State<TargetSizeForm> {
  late RangeValues _width = RangeValues(
    widget.initial.minWidth.toDouble(),
    widget.initial.maxWidth.toDouble(),
  );
  late RangeValues _height = RangeValues(
    widget.initial.minHeight.toDouble(),
    widget.initial.maxHeight.toDouble(),
  );

  TargetSize get _size => TargetSize(
    minWidth: _width.start.round(),
    maxWidth: _width.end.round(),
    minHeight: _height.start.round(),
    maxHeight: _height.end.round(),
  );

  Widget _range(
    String title,
    RangeValues values,
    ValueChanged<RangeValues> onChanged,
    Key key,
  ) {
    final t = context.cs;
    final l = context.l10n;
    final label = l.detectionSizeRange(
      values.start.round(),
      values.end.round(),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(child: Text(title, style: t.text.body)),
            Text(label, style: t.text.body.copyWith(color: t.colors.inkMuted)),
          ],
        ),
        RangeSlider(
          key: key,
          values: values,
          max: 100,
          divisions: 100,
          labels: RangeLabels(
            '${values.start.round()} %',
            '${values.end.round()} %',
          ),
          onChanged: onChanged,
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(l.detectionSizeHelper, style: t.text.caption),
        const SizedBox(height: CsSpace.s16),
        _range(
          l.detectionSizeWidth,
          _width,
          (v) => setState(() => _width = v),
          const Key('detection.size.width'),
        ),
        const SizedBox(height: CsSpace.s8),
        _range(
          l.detectionSizeHeight,
          _height,
          (v) => setState(() => _height = v),
          const Key('detection.size.height'),
        ),
        const SizedBox(height: CsSpace.s24),
        ButtonPair(
          first: CsButton.secondary(
            key: const Key('detection.size.any'),
            label: l.detectionSizeReset,
            onPressed: _size.any
                ? null
                : () => setState(() {
                    _width = const RangeValues(0, 100);
                    _height = const RangeValues(0, 100);
                  }),
          ),
          second: CsButton(
            key: const Key('detection.size.save'),
            label: l.commonSave,
            onPressed: _size == widget.initial
                ? null
                : () => Navigator.of(context).pop(_size),
          ),
        ),
      ],
    );
  }
}

/// Times of day with their own sensitivity (motion). Resolves with every
/// period, in order.
Future<List<SensitivityPeriod>?> showPeriodsSheet(
  BuildContext context,
  List<SensitivityPeriod> current,
  DetectionLevel range,
) => showCsSheet<List<SensitivityPeriod>>(
  context,
  title: context.l10n.detectionPeriods,
  scrollable: true,
  builder: (_) => PeriodsForm(initial: current, range: range),
);

class PeriodsForm extends StatefulWidget {
  const PeriodsForm({required this.initial, required this.range, super.key});
  final List<SensitivityPeriod> initial;

  /// The sensitivity's range (the motion sensitivity's).
  final DetectionLevel range;

  @override
  State<PeriodsForm> createState() => _PeriodsFormState();
}

class _PeriodsFormState extends State<PeriodsForm> {
  late final List<SensitivityPeriod> _periods = [...widget.initial];

  bool get _valid => _periods.every((p) => p.start.compareTo(p.end) < 0);

  bool get _changed {
    for (var i = 0; i < _periods.length; i++) {
      if (_periods[i] != widget.initial[i]) return true;
    }
    return false;
  }

  void _set(int i, SensitivityPeriod p) => setState(() => _periods[i] = p);

  Future<void> _pick(int i, {required bool start}) async {
    final p = _periods[i];
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? p.start : p.end),
    );
    if (picked == null || !mounted) return;
    final hm = formatHm(picked);
    _set(i, start ? p.copyWith(start: hm) : p.copyWith(end: hm));
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(l.detectionPeriodsHelper, style: t.text.caption),
        for (final (i, p) in _periods.indexed) ...[
          const SizedBox(height: CsSpace.s12),
          CsGroup(
            children: [
              CsSwitchRow(
                key: Key('detection.period.$i'),
                icon: CsIcons.clock,
                title: l.detectionPeriodRange(
                  hmLabel(p.start, locale),
                  hmLabel(p.end, locale),
                ),
                value: p.enabled,
                onChanged: (on) => _set(i, p.copyWith(enabled: on)),
              ),
              if (p.enabled) ...[
                CsRow(
                  key: Key('detection.period.$i.start'),
                  title: l.detectionPeriodStart,
                  value: hmLabel(p.start, locale),
                  onTap: () => _pick(i, start: true),
                ),
                CsRow(
                  key: Key('detection.period.$i.end'),
                  title: l.detectionPeriodEnd,
                  value: hmLabel(p.end, locale),
                  onTap: () => _pick(i, start: false),
                ),
                LevelSlider(
                  key: Key('detection.period.$i.sensitivity'),
                  title: l.detectionSensitivity,
                  level: widget.range.withValue(p.sensitivity),
                  label: (v) => '$v',
                  onChanged: (v) => _set(i, p.copyWith(sensitivity: v)),
                ),
              ],
            ],
          ),
        ],
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('detection.periods.save'),
          label: l.commonSave,
          onPressed: _changed && _valid
              ? () => Navigator.of(context).pop(_periods)
              : null,
        ),
      ],
    );
  }
}
