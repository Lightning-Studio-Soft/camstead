import 'dart:async';

import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/automations/domain/automation_templates.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/widgets/automation_labels.dart';
import 'package:camstead/features/automations/presentation/widgets/step_sheets.dart';
import 'package:camstead/features/automations/presentation/widgets/trigger_sheets.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class AutomationEditScreen extends StatelessWidget {
  const AutomationEditScreen({required this.args, super.key});
  final AutomationEditArgs args;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<AutomationEditCubit>(param1: hub, param2: args);
        unawaited(cubit.load());
        return cubit;
      },
      child: const AutomationEditView(),
    ),
  );
}

const List<String> _kinds = automationKinds;

const _cooldowns = [10, 30, 60, 300, 1800];

/// Several triggers (ADR 0042): any of them, or all of them within a
/// window and maybe in order, each a row that opens its sheet.
class _Combined extends StatelessWidget {
  const _Combined({
    required this.combined,
    required this.cameras,
    required this.onEdit,
    required this.onAdd,
  });

  final CombinedTrigger combined;
  final List<Camera> cameras;
  final void Function(int index, AutomationTrigger trigger) onEdit;
  final VoidCallback onAdd;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AutomationEditCubit>();
    final c = combined;
    final all = c.match == TriggerMatch.all;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSegmented<TriggerMatch>(
          key: const Key('automations.match'),
          segments: [
            CsSegment(
              value: TriggerMatch.any,
              key: const Key('automations.match.any'),
              label: l.smartLinkingAnyOf,
            ),
            CsSegment(
              value: TriggerMatch.all,
              key: const Key('automations.match.all'),
              label: l.smartLinkingAllOf,
            ),
          ],
          selected: c.match,
          onChanged: cubit.setMatch,
        ),
        const SizedBox(height: CsSpace.s8),
        Text(
          all ? l.smartLinkingAllHint : l.smartLinkingAnyHint,
          style: t.text.caption.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s12),
        CsGroup(
          key: const Key('automations.triggers'),
          children: [
            for (final (i, leaf) in c.triggers.indexed)
              CsRow(
                key: Key('automations.trigger.$i'),
                icon: triggerIcon(leaf),
                title: whenSummary(l, leaf, cameras),
                subtitle: all && c.inOrder
                    ? (i == 0 ? l.smartLinkingFirst : l.smartLinkingThen)
                    : null,
                onTap: () => onEdit(i, leaf),
                trailing: CsCircleButton(
                  key: Key('automations.removeTrigger.$i'),
                  icon: CsIcons.trash,
                  size: 36,
                  semanticsLabel: l.smartLinkingRemove,
                  onPressed: () => cubit.removeTrigger(i),
                ),
              ),
          ],
        ),
        if (all) ...[
          const SizedBox(height: CsSpace.s12),
          Text(l.smartLinkingWithin, style: t.text.caption),
          const SizedBox(height: CsSpace.s8),
          Wrap(
            key: const Key('automations.within'),
            spacing: CsSpace.s8,
            runSpacing: CsSpace.s8,
            children: [
              for (final w in {
                ...withinChoices,
                ?c.withinSeconds,
              }.toList()..sort())
                CsChip(
                  key: Key('automations.within.$w'),
                  label: secondsLabel(l, w),
                  selected: c.withinSeconds == w,
                  onTap: () => cubit.setWithin(w),
                ),
            ],
          ),
          const SizedBox(height: CsSpace.s12),
          CsGroup(
            children: [
              CsSwitchRow(
                key: const Key('automations.inOrder'),
                icon: CsIconsFill.sortAscending,
                title: l.smartLinkingInOrder,
                subtitle: l.smartLinkingInOrderHint,
                value: c.inOrder,
                onChanged: (v) => cubit.setInOrder(inOrder: v),
              ),
            ],
          ),
        ],
        if (c.triggers.length < AutomationLimits.maxTriggers) ...[
          const SizedBox(height: CsSpace.s12),
          CsButton.secondary(
            key: const Key('automations.addTrigger'),
            label: l.smartLinkingAddTrigger,
            icon: CsIcons.plus,
            size: CsButtonSize.compact,
            onPressed: onAdd,
          ),
        ],
      ],
    );
  }
}

/// The "When / If / Then" builder (ADR 0038). Changes wait for Save.
class AutomationEditView extends StatelessWidget {
  const AutomationEditView({super.key});

  Future<void> _rename(BuildContext context, String name) async {
    final cubit = context.read<AutomationEditCubit>();
    final l = context.l10n;
    final v = await showCsTextSheet(
      context,
      title: l.automationsName,
      label: l.automationsName,
      actionLabel: l.automationsDone,
      initial: name,
      maxLength: AutomationLimits.maxName,
      capitalization: TextCapitalization.sentences,
      fieldKey: const Key('automations.nameField'),
      actionKey: const Key('automations.nameDone'),
    );
    if (v != null) cubit.setName(v);
  }

  Future<void> _addStep(BuildContext context, AutomationEditState s) async {
    final cubit = context.read<AutomationEditCubit>();
    final l = context.l10n;
    final kind = await showCsSheet<String>(
      context,
      title: l.automationsStepsTitle,
      scrollable: true,
      builder: (_) =>
          AddStepSheet(mqtt: s.mqtt, email: s.email, phone: phoneOnlyActive()),
    );
    if (kind == null || !context.mounted) return;
    cubit.addStep(kind);
    final added = cubit.state.draft.actions.length - 1;
    // Steps with options open them at once (the webhook needs an address).
    if (cubit.state.draft.actions[added].action
        case RecordAction() ||
            LightAction() ||
            PresetAction() ||
            SirenAction() ||
            WebhookAction()) {
      await _editStep(context, added);
    }
  }

  Future<void> _editStep(BuildContext context, int index) async {
    final cubit = context.read<AutomationEditCubit>();
    final step = cubit.state.draft.actions[index];
    final next = await showCsSheet<AutomationStep>(
      context,
      scrollable: true,
      builder: (_) => StepSheet(cubit: cubit, step: step),
    );
    if (next != null) cubit.updateStep(index, next);
  }

  // ---- several triggers, conditions on cameras (ADR 0042)

  Future<void> _editTrigger(
    BuildContext context,
    int index,
    AutomationTrigger trigger,
  ) async {
    final cubit = context.read<AutomationEditCubit>();
    final next = await showCsSheet<AutomationTrigger>(
      context,
      scrollable: true,
      builder: (_) =>
          TriggerSheet(trigger: trigger, cameras: cubit.state.cameras),
    );
    if (next != null) cubit.updateTrigger(index, next);
  }

  Future<void> _addTrigger(BuildContext context) async {
    final cubit = context.read<AutomationEditCubit>()..addTrigger();
    // The new one opens at once, to pick what it waits for.
    if (cubit.state.combined case final c?) {
      await _editTrigger(context, c.triggers.length - 1, c.triggers.last);
    }
  }

  Future<void> _editCondition(
    BuildContext context, {
    int? index,
    CameraCondition? condition,
  }) async {
    final cubit = context.read<AutomationEditCubit>();
    final cameras = cubit.state.cameras;
    final start =
        condition ??
        CameraCondition(camera: cameras.first.id, state: CameraIs.offline.name);
    final next = await showCsSheet<CameraCondition>(
      context,
      scrollable: true,
      builder: (_) => ConditionSheet(condition: start, cameras: cameras),
    );
    if (next == null) return;
    index == null
        ? cubit.addCameraCondition(next)
        : cubit.updateCameraCondition(index, next);
  }

  Future<void> _pickTime(
    BuildContext context,
    GuestHours hours, {
    required bool start,
  }) async {
    final cubit = context.read<AutomationEditCubit>();
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? hours.start : hours.end),
    );
    if (picked == null) return;
    final hm = formatHm(picked);
    start ? cubit.setTimes(start: hm) : cubit.setTimes(end: hm);
  }

  Future<void> _delete(BuildContext context) async {
    final cubit = context.read<AutomationEditCubit>();
    final l = context.l10n;
    final ok = await showCsConfirm(
      context,
      title: l.automationsDeleteConfirm,
      helper: l.automationsDeleteHelper,
      confirmLabel: l.automationsDelete,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('automations.deleteConfirm'),
    );
    if (ok) await cubit.delete();
  }

  String _problemText(AppLocalizations l, DraftProblem p) => switch (p) {
    DraftProblem.name => l.automationsNeedName,
    DraftProblem.detection => l.automationsNeedDetection,
    DraftProblem.steps => l.automationsNeedStep,
    DraftProblem.condition => l.smartLinkingNeedCondition,
  };

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final cubit = context.read<AutomationEditCubit>();
    return BlocConsumer<AutomationEditCubit, AutomationEditState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case AutomationEditEffect.saved:
            CsToast.show(
              context,
              l.automationsSaved,
              kind: CsToastKind.success,
            );
          case AutomationEditEffect.deleted:
            context.pop();
          case AutomationEditEffect.tested:
            if (s.lastRun case final run?) {
              unawaited(
                showCsSheet<void>(
                  context,
                  title: l.automationsTestTitle,
                  scrollable: true,
                  builder: (_) => TestResultSheet(run: run),
                ),
              );
            }
          case AutomationEditEffect.invalid:
            if (s.problem case final p?) {
              CsToast.show(
                context,
                _problemText(l, p),
                kind: CsToastKind.warning,
              );
            }
          case AutomationEditEffect.failed:
            showFailure(context, s.failure);
          case null:
        }
      },
      builder: (context, s) {
        final d = s.draft;
        final trigger = d.trigger;
        final hours = d.conditions.hours;
        return Scaffold(
          appBar: CsAppBar(
            title: Text(
              s.isNew ? l.automationsNewTitle : l.automationsEditTitle,
            ),
          ),
          body: ListView(
            key: const Key('automations.edit'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                CsSpace.s40,
              ),
            ),
            children: [
              CsGroup(
                children: [
                  CsRow(
                    key: const Key('automations.name'),
                    icon: CsIconsFill.pencilSimple,
                    title: l.automationsName,
                    value: d.name,
                    onTap: () => unawaited(_rename(context, d.name)),
                  ),
                ],
              ),
              // ---- When
              CsSectionHeader(title: l.automationsWhen),
              if (trigger case final CombinedTrigger combined)
                _Combined(
                  combined: combined,
                  cameras: s.cameras,
                  onEdit: (i, t) => unawaited(_editTrigger(context, i, t)),
                  onAdd: () => unawaited(_addTrigger(context)),
                )
              else ...[
                Wrap(
                  key: const Key('automations.triggerKind'),
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [
                    CsChip(
                      key: const Key('automations.trigger.detection'),
                      icon: CsIconsFill.lightning,
                      label: l.automationsTriggerDetection,
                      selected: trigger is DetectionTrigger,
                      onTap: () => cubit.setTriggerKind(detection: true),
                    ),
                    CsChip(
                      key: const Key('automations.trigger.mode'),
                      icon: CsIconsFill.shieldCheck,
                      label: l.automationsTriggerMode,
                      selected: trigger is ModeTrigger,
                      onTap: () => cubit.setTriggerKind(detection: false),
                    ),
                  ],
                ),
                const SizedBox(height: CsSpace.s12),
                if (trigger case DetectionTrigger(
                  :final detections,
                  :final cameras,
                )) ...[
                  Wrap(
                    key: const Key('automations.kinds'),
                    spacing: CsSpace.s8,
                    runSpacing: CsSpace.s8,
                    children: [
                      for (final k in _kinds)
                        CsChip(
                          key: Key('automations.kind.$k'),
                          icon: k == Detection.visitor
                              ? CsIconsFill.bellRinging
                              : detectionIcon(k),
                          label: automationKindLabel(l, k),
                          selected: detections.contains(k),
                          onTap: () => cubit.toggleDetection(k),
                        ),
                    ],
                  ),
                  const SizedBox(height: CsSpace.s12),
                  Wrap(
                    key: const Key('automations.cameras'),
                    spacing: CsSpace.s8,
                    runSpacing: CsSpace.s8,
                    children: [
                      CsChip(
                        key: const Key('automations.camera.any'),
                        label: l.automationsAnyCamera,
                        selected: cameras.isEmpty,
                        onTap: () => cubit.toggleCamera(null),
                      ),
                      for (final c in s.cameras)
                        CsChip(
                          key: Key('automations.camera.${c.id}'),
                          icon: CsIconsFill.videoCamera,
                          label: c.name,
                          selected: cameras.contains(c.id),
                          onTap: () => cubit.toggleCamera(c.id),
                        ),
                    ],
                  ),
                ] else if (trigger case ModeTrigger(:final mode))
                  Wrap(
                    key: const Key('automations.modes'),
                    spacing: CsSpace.s8,
                    runSpacing: CsSpace.s8,
                    children: [
                      for (final m in [HubMode.away, HubMode.home])
                        CsChip(
                          key: Key('automations.when.${m.name}'),
                          icon: m == HubMode.away
                              ? CsIconsFill.signOut
                              : CsIconsFill.houseLine,
                          label: modeTriggerLabel(l, m),
                          selected: mode == m,
                          onTap: () => cubit.setTriggerMode(m),
                        ),
                    ],
                  ),
                if (trigger is DetectionTrigger || trigger is ModeTrigger) ...[
                  const SizedBox(height: CsSpace.s12),
                  CsButton.secondary(
                    key: const Key('automations.addTrigger'),
                    label: l.smartLinkingAddTrigger,
                    icon: CsIcons.plus,
                    size: CsButtonSize.compact,
                    onPressed: () => unawaited(_addTrigger(context)),
                  ),
                ],
              ],
              // ---- If
              CsSectionHeader(title: l.automationsIf),
              // A mode change can't also need a mode.
              if (trigger.modes.isEmpty) ...[
                Wrap(
                  key: const Key('automations.ifMode'),
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [
                    for (final m in <HubMode?>[
                      null,
                      HubMode.home,
                      HubMode.away,
                    ])
                      CsChip(
                        key: Key('automations.ifMode.${m?.name ?? 'any'}'),
                        label: switch (m) {
                          null => l.automationsAnyMode,
                          HubMode.home => l.modeHome,
                          HubMode.away => l.modeAway,
                        },
                        selected: d.conditions.mode == m,
                        onTap: () => cubit.setConditionMode(m),
                      ),
                  ],
                ),
                const SizedBox(height: CsSpace.s12),
              ],
              CsGroup(
                children: [
                  CsSwitchRow(
                    key: const Key('automations.hours'),
                    icon: CsIconsFill.clock,
                    title: l.automationsOnlyHours,
                    subtitle: l.automationsOnlyHoursHint,
                    value: hours != null,
                    onChanged: (on) => cubit.setHours(on: on),
                  ),
                ],
              ),
              if (hours != null) ...[
                const SizedBox(height: CsSpace.s12),
                Wrap(
                  key: const Key('automations.days'),
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [
                    for (final day in Weekday.values)
                      CsChip(
                        key: Key('automations.day.${day.name}'),
                        label: weekdayShort(day, locale),
                        selected: hours.days.contains(day),
                        onTap: () => cubit.toggleDay(day),
                      ),
                  ],
                ),
                const SizedBox(height: CsSpace.s12),
                CsGroup(
                  children: [
                    CsRow(
                      key: const Key('automations.from'),
                      icon: CsIconsFill.clock,
                      title: l.sharingGuestFrom,
                      value: hmLabel(hours.start, locale),
                      onTap: () =>
                          unawaited(_pickTime(context, hours, start: true)),
                    ),
                    CsRow(
                      key: const Key('automations.to'),
                      icon: CsIconsFill.clockCountdown,
                      title: l.sharingGuestTo,
                      value: hmLabel(hours.end, locale),
                      onTap: () =>
                          unawaited(_pickTime(context, hours, start: false)),
                    ),
                  ],
                ),
              ],
              // Other cameras' state (ADR 0042).
              if (d.conditions.cameras.isNotEmpty) ...[
                const SizedBox(height: CsSpace.s12),
                CsGroup(
                  key: const Key('automations.conditions'),
                  children: [
                    for (final (i, c) in d.conditions.cameras.indexed)
                      CsRow(
                        key: Key('automations.condition.$i'),
                        icon: cameraStateIcon(c.kind),
                        title: conditionLabel(l, c, s.cameras),
                        onTap: () => unawaited(
                          _editCondition(context, index: i, condition: c),
                        ),
                        trailing: CsCircleButton(
                          key: Key('automations.removeCondition.$i'),
                          icon: CsIcons.trash,
                          size: 36,
                          semanticsLabel: l.smartLinkingRemove,
                          onPressed: () => cubit.removeCameraCondition(i),
                        ),
                      ),
                  ],
                ),
              ],
              if (s.cameras.isNotEmpty &&
                  d.conditions.cameras.length <
                      AutomationLimits.maxCameraConditions) ...[
                const SizedBox(height: CsSpace.s12),
                CsButton.secondary(
                  key: const Key('automations.addCondition'),
                  label: l.smartLinkingAddCondition,
                  icon: CsIcons.plus,
                  size: CsButtonSize.compact,
                  onPressed: () => unawaited(_editCondition(context)),
                ),
              ],
              // ---- Then
              CsSectionHeader(title: l.automationsThen),
              if (d.actions.isNotEmpty)
                CsGroup(
                  key: const Key('automations.steps'),
                  children: [
                    for (final (i, step) in d.actions.indexed)
                      CsRow(
                        key: Key('automations.step.$i'),
                        icon: stepKindIcon(stepKindOf(step.action)),
                        title: stepTitle(l, step),
                        // The siren is loud: marked, and said so.
                        destructive: step.action is SirenAction,
                        subtitle: joinDot([
                          stepSubtitle(l, step, s.cameras, presets: s.presets),
                          if (step.action is SirenAction) l.automationsLoud,
                        ]),
                        onTap: () => unawaited(_editStep(context, i)),
                        trailing: CsCircleButton(
                          key: Key('automations.removeStep.$i'),
                          icon: CsIcons.trash,
                          size: 36,
                          semanticsLabel: l.automationsRemoveStep,
                          onPressed: () => cubit.removeStep(i),
                        ),
                      ),
                  ],
                ),
              if (d.actions.length < AutomationLimits.maxSteps) ...[
                const SizedBox(height: CsSpace.s12),
                CsButton.secondary(
                  key: const Key('automations.addStep'),
                  label: l.automationsAddStep,
                  icon: CsIcons.plus,
                  size: CsButtonSize.compact,
                  onPressed: () => unawaited(_addStep(context, s)),
                ),
              ],
              // ---- Cooldown
              CsSectionHeader(title: l.automationsCooldown),
              Wrap(
                key: const Key('automations.cooldown'),
                spacing: CsSpace.s8,
                runSpacing: CsSpace.s8,
                children: [
                  for (final c in {
                    ..._cooldowns,
                    d.cooldownSeconds,
                  }.toList()..sort())
                    CsChip(
                      key: Key('automations.cooldown.$c'),
                      label: secondsLabel(l, c),
                      selected: d.cooldownSeconds == c,
                      onTap: () => cubit.setCooldown(c),
                    ),
                ],
              ),
              const SizedBox(height: CsSpace.s8),
              Text(
                l.automationsCooldownHint,
                style: t.text.caption.copyWith(color: t.colors.inkMuted),
              ),
              const SizedBox(height: CsSpace.s32),
              CsButton(
                key: const Key('automations.save'),
                label: l.automationsSave,
                loading: s.saving,
                onPressed: s.busy ? null : () => unawaited(cubit.save()),
              ),
              const SizedBox(height: CsSpace.s8),
              CsButton.secondary(
                key: const Key('automations.test'),
                label: l.automationsTest,
                icon: CsIcons.play,
                loading: s.testing,
                onPressed: s.busy ? null : () => unawaited(cubit.test()),
              ),
              if (!s.isNew) ...[
                const SizedBox(height: CsSpace.s8),
                CsButton.ghost(
                  key: const Key('automations.delete'),
                  label: l.automationsDelete,
                  expand: true,
                  size: CsButtonSize.large,
                  loading: s.deleting,
                  onPressed: s.busy ? null : () => unawaited(_delete(context)),
                ),
              ],
            ],
          ),
        );
      },
    );
  }
}
