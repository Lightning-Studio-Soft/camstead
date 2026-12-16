import 'dart:async';

import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/automations/domain/automation_templates.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/widgets/automation_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Add step → every action, with a line on what it does. Email and MQTT
/// say so when the hub can't (in Phone only, that they need a hub); the
/// siren is marked loud.
class AddStepSheet extends StatelessWidget {
  const AddStepSheet({
    required this.mqtt,
    required this.email,
    this.phone = false,
    super.key,
  });

  final bool mqtt;
  final bool email;

  /// Phone only: the hub's email and MQTT bridge need a hub at home.
  final bool phone;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        for (final kind in stepKinds)
          CsRow(
            key: Key('automations.addStep.$kind'),
            icon: stepKindIcon(kind),
            title: stepKindLabel(l, kind),
            destructive: kind == 'siren',
            subtitle: switch (kind) {
              'email' || 'mqtt' when phone => l.automationsReasonNeedsHub,
              'email' when !email => l.automationsActionEmailOff,
              'mqtt' when !mqtt => l.automationsActionMqttOff,
              _ => stepKindHint(l, kind),
            },
            onTap:
                ((kind == 'email' || kind == 'mqtt') && phone) ||
                    (kind == 'email' && !email) ||
                    (kind == 'mqtt' && !mqtt)
                ? null
                : () => Navigator.of(context).pop(kind),
          ),
      ],
    );
  }
}

/// A step's options: its camera, how long, the preset, the webhook's
/// address and secret, and a wait before it. Done hands the step back.
class StepSheet extends StatefulWidget {
  const StepSheet({required this.cubit, required this.step, super.key});

  final AutomationEditCubit cubit;
  final AutomationStep step;

  @override
  State<StepSheet> createState() => _StepSheetState();
}

class _StepSheetState extends State<StepSheet> {
  late AutomationStep _step = widget.step;

  static const _recordSeconds = [10, 30, 60, 120];
  static const _lightSeconds = [30, 60, 300, 900];
  static const _sirenSeconds = [5, 10, 30];
  static const _delays = [0, 5, 10, 30, 60, 300];

  void _set(StepAction a) {
    setState(() => _step = _step.copyWith(action: a));
    if (a case PresetAction(:final camera)) {
      unawaited(widget.cubit.presetsFor(camera));
    }
  }

  /// The cameras a step can act on.
  List<String> _cameraChoices(AutomationEditState s, StepAction a) {
    bool can(Camera c) => switch (a) {
      LightAction() => c.capabilities.light,
      SirenAction() => c.capabilities.siren,
      PrivacyAction() => c.capabilities.privacy,
      PresetAction() => c.capabilities.ptz?.presets ?? false,
      _ => true,
    };
    final all = a is! RecordAction && a is! PresetAction;
    return [
      if (s.detection) triggerCamera,
      if (all) allCameras,
      for (final c in s.cameras)
        if (can(c)) c.id,
    ];
  }

  StepAction _withCamera(StepAction a, String camera) => switch (a) {
    RecordAction(:final seconds) => RecordAction(
      camera: camera,
      seconds: seconds,
    ),
    LightAction(:final seconds, :final brightness) => LightAction(
      camera: camera,
      seconds: seconds,
      brightness: brightness,
    ),
    PresetAction(:final preset) => PresetAction(camera: camera, preset: preset),
    PrivacyAction(:final on) => PrivacyAction(camera: camera, on: on),
    SirenAction(:final seconds) => SirenAction(
      camera: camera,
      seconds: seconds,
    ),
    _ => a,
  };

  StepAction _withSeconds(StepAction a, int seconds) => switch (a) {
    RecordAction(:final camera) => RecordAction(
      camera: camera,
      seconds: seconds,
    ),
    LightAction(:final camera, :final brightness) => LightAction(
      camera: camera,
      seconds: seconds,
      brightness: brightness,
    ),
    SirenAction(:final camera) => SirenAction(camera: camera, seconds: seconds),
    _ => a,
  };

  Future<void> _text({
    required String title,
    required String initial,
    required void Function(String v) apply,
    bool obscure = false,
    Key? fieldKey,
  }) async {
    final l = context.l10n;
    final v = await showCsTextSheet(
      context,
      title: title,
      label: title,
      actionLabel: l.automationsDone,
      initial: initial,
      capitalization: TextCapitalization.none,
      keyboardType: obscure ? null : TextInputType.url,
      obscure: obscure,
      fieldKey: fieldKey,
      actionKey: const Key('automations.textDone'),
    );
    if (v != null && mounted) apply(v.trim());
  }

  Widget _chips(String title, List<Widget> chips) {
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

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocBuilder<AutomationEditCubit, AutomationEditState>(
      bloc: widget.cubit,
      builder: (context, s) {
        final a = _step.action;
        final camera = a.camera;
        final seconds = switch (a) {
          RecordAction(:final seconds) => (seconds, _recordSeconds),
          LightAction(:final seconds) => (seconds, _lightSeconds),
          SirenAction(:final seconds) => (seconds, _sirenSeconds),
          _ => null,
        };
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              children: [
                Icon(
                  stepKindIcon(stepKindOf(a)),
                  color: a is SirenAction ? t.colors.danger : t.colors.primary,
                ),
                const SizedBox(width: CsSpace.s8),
                Expanded(
                  child: Text(stepTitle(l, _step), style: t.text.headline),
                ),
              ],
            ),
            if (stepKindHint(l, stepKindOf(a)) case final hint
                when hint.isNotEmpty) ...[
              const SizedBox(height: CsSpace.s4),
              Text(
                hint,
                key: Key('automations.stepHint.${a.kind}'),
                style: t.text.caption.copyWith(
                  color: a is SirenAction ? t.colors.danger : null,
                ),
              ),
            ],
            if (camera != null)
              _chips(l.automationsCamera, [
                for (final id in _cameraChoices(s, a))
                  CsChip(
                    key: Key('automations.stepCamera.$id'),
                    label: cameraName(l, id, s.cameras),
                    selected: camera == id,
                    onTap: () => _set(_withCamera(a, id)),
                  ),
              ]),
            if (seconds case (final value, final choices))
              _chips(l.automationsFor, [
                for (final n in {...choices, value}.toList()..sort())
                  CsChip(
                    key: Key('automations.stepSeconds.$n'),
                    label: secondsLabel(l, n),
                    selected: value == n,
                    onTap: () => _set(_withSeconds(a, n)),
                  ),
              ]),
            if (a case PresetAction(:final camera, :final preset))
              _chips(l.automationsPreset, [
                for (final (id, label) in _presetSlots(l, s, camera, preset))
                  CsChip(
                    key: Key('automations.stepPreset.$id'),
                    label: label,
                    selected: preset == id,
                    onTap: () => _set(PresetAction(camera: camera, preset: id)),
                  ),
              ]),
            if (a case PrivacyAction(:final camera, :final on))
              _chips(l.automationsActionPrivacyHint, [
                for (final v in [true, false])
                  CsChip(
                    key: Key('automations.stepPrivacy.$v'),
                    label: v
                        ? l.automationsActionPrivacyOn
                        : l.automationsActionPrivacyOff,
                    selected: on == v,
                    onTap: () => _set(PrivacyAction(camera: camera, on: v)),
                  ),
              ]),
            if (a case ModeAction(:final mode))
              _chips(l.automationsActionModeHint, [
                for (final m in HubMode.values)
                  CsChip(
                    key: Key('automations.stepMode.${m.name}'),
                    label: m == HubMode.away ? l.modeAway : l.modeHome,
                    selected: mode == m,
                    onTap: () => _set(ModeAction(m)),
                  ),
              ]),
            if (a case final WebhookAction w) ...[
              const SizedBox(height: CsSpace.s16),
              CsGroup(
                children: [
                  CsRow(
                    key: const Key('automations.webhookUrl'),
                    icon: CsIconsFill.link,
                    title: l.automationsWebhookUrl,
                    subtitle: w.url.isEmpty ? null : w.url,
                    onTap: () => unawaited(
                      _text(
                        title: l.automationsWebhookUrl,
                        initial: w.url,
                        fieldKey: const Key('automations.webhookUrlField'),
                        apply: (v) => _set(w.copyWith(url: v)),
                      ),
                    ),
                  ),
                  CsRow(
                    key: const Key('automations.webhookHeader'),
                    icon: CsIconsFill.tag,
                    title: l.automationsWebhookHeader,
                    value: w.header ?? 'X-Camstead-Secret',
                    onTap: () => unawaited(
                      _text(
                        title: l.automationsWebhookHeader,
                        initial: w.header ?? '',
                        apply: (v) => _set(
                          v.isEmpty
                              ? w.copyWith(clearHeader: true)
                              : w.copyWith(header: v),
                        ),
                      ),
                    ),
                  ),
                  CsRow(
                    key: const Key('automations.webhookSecret'),
                    icon: CsIconsFill.key,
                    title: l.automationsWebhookSecret,
                    subtitle: l.automationsWebhookSecretHint,
                    value:
                        (w.secret?.isNotEmpty ?? false) ||
                            (w.hasSecret && w.secret == null)
                        ? l.automationsWebhookSecretSaved
                        : l.automationsWebhookSecretNone,
                    onTap: () => unawaited(
                      _text(
                        title: l.automationsWebhookSecret,
                        initial: '',
                        obscure: true,
                        fieldKey: const Key('automations.webhookSecretField'),
                        apply: (v) => _set(w.copyWith(secret: v)),
                      ),
                    ),
                  ),
                ],
              ),
            ],
            _chips(l.automationsDelay, [
              for (final d in {..._delays, _step.delaySeconds}.toList()..sort())
                CsChip(
                  key: Key('automations.stepDelay.$d'),
                  label: d == 0 ? l.automationsNoDelay : secondsLabel(l, d),
                  selected: _step.delaySeconds == d,
                  onTap: () =>
                      setState(() => _step = _step.copyWith(delaySeconds: d)),
                ),
            ]),
            const SizedBox(height: CsSpace.s24),
            CsButton(
              key: const Key('automations.stepDone'),
              label: l.automationsDone,
              onPressed: () => Navigator.of(context).pop(_step),
            ),
          ],
        );
      },
    );
  }
}

/// The camera's presets by name, or the first slots by number until they're
/// read (or for the camera that saw it); the chosen one always among them.
List<(int, String)> _presetSlots(
  AppLocalizations l,
  AutomationEditState s,
  String camera,
  int chosen,
) {
  final known = s.presets[camera] ?? const [];
  final slots = known.isNotEmpty
      ? [
          for (final p in known)
            (
              p.id,
              p.name.isEmpty ? l.automationsPresetNumber(p.id + 1) : p.name,
            ),
        ]
      : [for (var i = 0; i < 5; i++) (i, l.automationsPresetNumber(i + 1))];
  if (!slots.any((x) => x.$1 == chosen)) {
    slots.add((chosen, l.automationsPresetNumber(chosen + 1)));
  }
  return slots;
}

/// What a test run did, step by step.
class TestResultSheet extends StatelessWidget {
  const TestResultSheet({required this.run, super.key});

  final AutomationRun run;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final c = context.cs.colors;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        CsGroup(
          children: [
            for (final (i, r) in run.results.indexed)
              CsRow(
                key: Key('automations.result.$i'),
                icon: stepKindIcon(r.action),
                title: stepKindLabel(l, r.action),
                subtitle: r.outcome == StepOutcome.ok
                    ? null
                    : reasonLabel(l, r.reason),
                trailing: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      outcomeLabel(l, r.outcome),
                      style: context.cs.text.caption.copyWith(
                        color: switch (r.outcome) {
                          StepOutcome.ok => c.success,
                          StepOutcome.skipped => c.inkMuted,
                          StepOutcome.failed => c.danger,
                        },
                      ),
                    ),
                    const SizedBox(width: CsSpace.s4),
                    Icon(
                      switch (r.outcome) {
                        StepOutcome.ok => CsIconsFill.checkCircle,
                        StepOutcome.skipped => CsIconsFill.minusCircle,
                        StepOutcome.failed => CsIconsFill.xCircle,
                      },
                      size: 18,
                      color: switch (r.outcome) {
                        StepOutcome.ok => c.success,
                        StepOutcome.skipped => c.inkMuted,
                        StepOutcome.failed => c.danger,
                      },
                    ),
                  ],
                ),
              ),
          ],
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('automations.resultsDone'),
          label: l.automationsDone,
          onPressed: () => Navigator.of(context).pop(),
        ),
      ],
    );
  }
}
