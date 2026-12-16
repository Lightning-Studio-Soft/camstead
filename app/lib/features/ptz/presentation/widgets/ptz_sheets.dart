import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// A preset's name as the camera keeps it: trimmed, one line, at most
/// [maxBytes] bytes of UTF-8. Null when nothing's left.
String? presetName(String raw, int maxBytes) {
  var name = raw.replaceAll(RegExp(r'[\r\n\t]'), ' ').trim();
  while (name.isNotEmpty && utf8.encode(name).length > maxBytes) {
    name = name.substring(0, name.length - 1).trimRight();
  }
  return name.isEmpty ? null : name;
}

/// Asks for a preset's name; null when cancelled or empty.
Future<String?> askPresetName(
  BuildContext context, {
  required String title,
  required int maxNameLength,
  String initial = '',
  String? actionLabel,
}) async {
  final l = context.l10n;
  final raw = await showCsTextSheet(
    context,
    title: title,
    label: l.ptzPresetName,
    actionLabel: actionLabel ?? l.commonSave,
    initial: initial,
    maxLength: maxNameLength,
    capitalization: TextCapitalization.sentences,
    fieldKey: const Key('ptz.presetName'),
    actionKey: const Key('ptz.presetName.save'),
  );
  return raw == null ? null : presetName(raw, maxNameLength);
}

enum _PresetAction { rename, delete }

/// Rename or delete [preset] (Camera settings → Pan and tilt).
Future<void> showPresetActions(
  BuildContext context, {
  required PtzPreset preset,
  required int maxNameLength,
  required Future<void> Function(String name) rename,
  required Future<void> Function() delete,
}) async {
  final l = context.l10n;
  final action = await showCsSheet<_PresetAction>(
    context,
    title: preset.name,
    builder: (sheet) => CsGroup(
      children: [
        CsRow(
          key: const Key('ptz.preset.rename'),
          icon: CsIcons.pencilSimple,
          title: l.commonRename,
          subtitle: l.ptzPresetRenameHint,
          onTap: () => Navigator.of(sheet).pop(_PresetAction.rename),
        ),
        CsRow(
          key: const Key('ptz.preset.delete'),
          icon: CsIcons.trash,
          title: l.ptzPresetDelete,
          destructive: true,
          onTap: () => Navigator.of(sheet).pop(_PresetAction.delete),
        ),
      ],
    ),
  );
  if (!context.mounted) return;
  switch (action) {
    case _PresetAction.rename:
      final name = await askPresetName(
        context,
        title: l.ptzPresetRenameTitle,
        maxNameLength: maxNameLength,
        initial: preset.name,
      );
      if (name != null && name != preset.name) await rename(name);
    case _PresetAction.delete:
      final ok = await showCsConfirm(
        context,
        title: l.ptzPresetDeleteTitle(preset.name),
        confirmLabel: l.ptzPresetDelete,
        cancelLabel: l.commonCancel,
        confirmKey: const Key('ptz.preset.deleteConfirm'),
      );
      if (ok) await delete();
    case null:
      break;
  }
}

/// The patrol's stops: which presets, in their order, how long it waits at
/// each and how fast it moves. Resolves with the new stops.
Future<List<PatrolStop>?> showPatrolSheet(
  BuildContext context, {
  required PtzPatrol patrol,
  required List<PtzPreset> presets,
}) => showCsSheet<List<PatrolStop>>(
  context,
  title: context.l10n.ptzPatrolStops,
  scrollable: true,
  builder: (_) => PatrolForm(patrol: patrol, presets: presets),
);

class PatrolForm extends StatefulWidget {
  const PatrolForm({required this.patrol, required this.presets, super.key});
  final PtzPatrol patrol;
  final List<PtzPreset> presets;

  @override
  State<PatrolForm> createState() => _PatrolFormState();
}

class _PatrolFormState extends State<PatrolForm> {
  late final Set<int> _on = {for (final s in widget.patrol.stops) s.preset};
  late int _dwell = widget.patrol.dwell.clamp(
    widget.patrol.stops.firstOrNull?.dwellSeconds ?? 10,
  );
  late int _speed = widget.patrol.speed.clamp(
    widget.patrol.stops.firstOrNull?.speed ?? 32,
  );

  List<PatrolStop> get _stops => [
    for (final p in widget.presets)
      if (_on.contains(p.id))
        PatrolStop(preset: p.id, dwellSeconds: _dwell, speed: _speed),
  ];

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final b = widget.patrol;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsGroup(
          children: [
            for (final p in widget.presets)
              CsSwitchRow(
                key: Key('ptz.patrol.stop.${p.id}'),
                icon: CsIcons.mapPin,
                title: p.name,
                value: _on.contains(p.id),
                onChanged: (on) => setState(() {
                  if (on) {
                    _on.add(p.id);
                  } else {
                    _on.remove(p.id);
                  }
                }),
              ),
          ],
        ),
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            LevelSlider(
              key: const Key('ptz.patrol.dwell'),
              icon: CsIcons.timer,
              title: l.ptzPatrolDwell,
              level: DetectionLevel(
                value: _dwell,
                min: b.dwell.min,
                max: b.dwell.max,
              ),
              label: l.ptzSeconds,
              onChanged: (v) => setState(() => _dwell = v),
            ),
            LevelSlider(
              key: const Key('ptz.patrol.speed'),
              icon: CsIcons.gauge,
              title: l.ptzPatrolSpeed,
              level: DetectionLevel(
                value: _speed,
                min: b.speed.min,
                max: b.speed.max,
              ),
              label: (v) => '$v',
              onChanged: (v) => setState(() => _speed = v),
            ),
          ],
        ),
        if (_on.length == 1) ...[
          const SizedBox(height: CsSpace.s8),
          Text(l.ptzPatrolNeedsTwo, style: t.text.caption),
        ],
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('ptz.patrol.save'),
          label: l.commonSave,
          onPressed: _on.length == 1
              ? null
              : () => Navigator.of(context).pop(_stops),
        ),
      ],
    );
  }
}
