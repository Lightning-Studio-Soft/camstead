import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';

import 'package:camstead/features/automations/presentation/widgets/automation_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// The kinds a rule can wait for, most specific first.
const List<String> automationKinds = [
  Detection.person,
  Detection.vehicle,
  Detection.pet,
  Detection.visitor,
  Detection.cry,
  Detection.sound,
  Detection.motion,
];

/// A combined trigger's windows and a condition's "lately" (seconds).
const List<int> withinChoices = [10, 30, 60, 300];
const List<int> latelyChoices = [30, 60, 300, 1800];

Widget _chips(BuildContext context, String title, List<Widget> chips) {
  final t = context.cs;
  return Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      const SizedBox(height: CsSpace.s16),
      Text(title, style: t.text.caption),
      const SizedBox(height: CsSpace.s8),
      Wrap(spacing: CsSpace.s8, runSpacing: CsSpace.s8, children: chips),
    ],
  );
}

/// One of a combined trigger's triggers (ADR 0042): a detection on some
/// cameras or any, or the hub switching mode. Done hands it back.
class TriggerSheet extends StatefulWidget {
  const TriggerSheet({required this.trigger, required this.cameras, super.key});

  final AutomationTrigger trigger;
  final List<Camera> cameras;

  @override
  State<TriggerSheet> createState() => _TriggerSheetState();
}

class _TriggerSheetState extends State<TriggerSheet> {
  late AutomationTrigger _t = widget.trigger;

  void _toggleKind(DetectionTrigger d, String k) {
    final kinds = [...d.detections];
    kinds.contains(k) ? kinds.remove(k) : kinds.add(k);
    setState(() => _t = d.copyWith(detections: kinds));
  }

  void _toggleCamera(DetectionTrigger d, String? id) {
    if (id == null) {
      setState(() => _t = d.copyWith(cameras: const []));
      return;
    }
    final cameras = [...d.cameras];
    cameras.contains(id) ? cameras.remove(id) : cameras.add(id);
    setState(() => _t = d.copyWith(cameras: cameras));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final trigger = _t;
    final ready = switch (trigger) {
      DetectionTrigger(:final detections) => detections.isNotEmpty,
      _ => true,
    };
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(l.smartLinkingTriggerTitle, style: t.text.headline),
        const SizedBox(height: CsSpace.s12),
        Wrap(
          spacing: CsSpace.s8,
          runSpacing: CsSpace.s8,
          children: [
            CsChip(
              key: const Key('triggerSheet.detection'),
              icon: CsIconsFill.lightning,
              label: l.automationsTriggerDetection,
              selected: trigger is DetectionTrigger,
              onTap: () => setState(
                () =>
                    _t = const DetectionTrigger(detections: [Detection.person]),
              ),
            ),
            CsChip(
              key: const Key('triggerSheet.mode'),
              icon: CsIconsFill.shieldCheck,
              label: l.automationsTriggerMode,
              selected: trigger is ModeTrigger,
              onTap: () => setState(() => _t = const ModeTrigger(HubMode.away)),
            ),
          ],
        ),
        if (trigger case final DetectionTrigger d) ...[
          _chips(context, l.automationsTriggerDetection, [
            for (final k in automationKinds)
              CsChip(
                key: Key('triggerSheet.kind.$k'),
                icon: k == Detection.visitor
                    ? CsIconsFill.bellRinging
                    : detectionIcon(k),
                label: automationKindLabel(l, k),
                selected: d.detections.contains(k),
                onTap: () => _toggleKind(d, k),
              ),
          ]),
          _chips(context, l.automationsCamera, [
            CsChip(
              key: const Key('triggerSheet.camera.any'),
              label: l.automationsAnyCamera,
              selected: d.cameras.isEmpty,
              onTap: () => _toggleCamera(d, null),
            ),
            for (final c in widget.cameras)
              CsChip(
                key: Key('triggerSheet.camera.${c.id}'),
                icon: CsIconsFill.videoCamera,
                label: c.name,
                selected: d.cameras.contains(c.id),
                onTap: () => _toggleCamera(d, c.id),
              ),
          ]),
        ] else if (trigger case ModeTrigger(:final mode))
          _chips(context, l.automationsTriggerMode, [
            for (final m in [HubMode.away, HubMode.home])
              CsChip(
                key: Key('triggerSheet.when.${m.name}'),
                icon: m == HubMode.away
                    ? CsIconsFill.signOut
                    : CsIconsFill.houseLine,
                label: modeTriggerLabel(l, m),
                selected: mode == m,
                onTap: () => setState(() => _t = ModeTrigger(m)),
              ),
          ]),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('triggerSheet.done'),
          label: l.automationsDone,
          onPressed: ready ? () => Navigator.of(context).pop(_t) : null,
        ),
      ],
    );
  }
}

/// A condition on another camera (ADR 0042): which camera, and how it must
/// be: privacy on or off, online or offline, or what it saw lately. Done
/// hands it back.
class ConditionSheet extends StatefulWidget {
  const ConditionSheet({
    required this.condition,
    required this.cameras,
    super.key,
  });

  final CameraCondition condition;
  final List<Camera> cameras;

  @override
  State<ConditionSheet> createState() => _ConditionSheetState();
}

class _ConditionSheetState extends State<ConditionSheet> {
  late CameraCondition _c = widget.condition;

  void _toggleKind(String k) {
    final kinds = [..._c.detections];
    kinds.contains(k) ? kinds.remove(k) : kinds.add(k);
    setState(() => _c = _c.copyWith(detections: kinds));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final kind = _c.kind;
    final seen = kind?.needsDetections ?? false;
    final ready = !seen || _c.detections.isNotEmpty;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(l.smartLinkingConditionTitle, style: t.text.headline),
        const SizedBox(height: CsSpace.s4),
        Text(l.smartLinkingConditionHint, style: t.text.caption),
        _chips(context, l.automationsCamera, [
          for (final c in widget.cameras)
            CsChip(
              key: Key('conditionSheet.camera.${c.id}'),
              icon: CsIconsFill.videoCamera,
              label: c.name,
              selected: _c.camera == c.id,
              onTap: () => setState(() => _c = _c.copyWith(camera: c.id)),
            ),
        ]),
        _chips(context, l.smartLinkingState, [
          for (final s in CameraIs.values)
            CsChip(
              key: Key('conditionSheet.state.${s.name}'),
              icon: cameraStateIcon(s),
              label: cameraStateLabel(l, s),
              selected: kind == s,
              onTap: () => setState(() => _c = _c.copyWith(kind: s)),
            ),
        ]),
        if (seen) ...[
          _chips(context, l.smartLinkingSaw, [
            for (final k in automationKinds)
              CsChip(
                key: Key('conditionSheet.kind.$k'),
                icon: k == Detection.visitor
                    ? CsIconsFill.bellRinging
                    : detectionIcon(k),
                label: automationKindLabel(l, k),
                selected: _c.detections.contains(k),
                onTap: () => _toggleKind(k),
              ),
          ]),
          _chips(context, l.smartLinkingLately, [
            for (final s in {
              ...latelyChoices,
              ?_c.withinSeconds,
            }.toList()..sort())
              CsChip(
                key: Key('conditionSheet.within.$s'),
                label: secondsLabel(l, s),
                selected: _c.withinSeconds == s,
                onTap: () => setState(() => _c = _c.copyWith(withinSeconds: s)),
              ),
          ]),
        ],
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('conditionSheet.done'),
          label: l.automationsDone,
          onPressed: ready ? () => Navigator.of(context).pop(_c) : null,
        ),
      ],
    );
  }
}
