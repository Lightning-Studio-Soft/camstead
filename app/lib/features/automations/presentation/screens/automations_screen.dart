import 'dart:async';

import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/automations/automations_routes.dart';
import 'package:camstead/features/automations/domain/automation_templates.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/cubit/automations_cubit.dart';
import 'package:camstead/features/automations/presentation/widgets/automation_labels.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class AutomationsScreen extends StatelessWidget {
  const AutomationsScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<AutomationsCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: AutomationsView(phone: phoneOnlyActive()),
    ),
  );
}

/// Settings → Automations (ADR 0038): each rule with what sets it off, its
/// switch and its last run; Add starts from a template. In Phone only the
/// hub is this app's own, which runs them only while it's open.
class AutomationsView extends StatelessWidget {
  const AutomationsView({this.phone = false, super.key});

  /// The hub is this app's own (Phone only).
  final bool phone;

  Future<void> _open(BuildContext context, AutomationEditArgs args) async {
    final cubit = context.read<AutomationsCubit>();
    await context.push<void>(AutomationsPaths.edit, extra: args);
    if (!cubit.isClosed) await cubit.reload();
  }

  Future<void> _add(BuildContext context) async {
    final picked = await showCsSheet<AutomationTemplate>(
      context,
      title: context.l10n.automationsTemplatesTitle,
      scrollable: true,
      builder: (_) => const TemplateSheet(),
    );
    if (picked == null || !context.mounted) return;
    await _start(context, picked);
  }

  /// A new rule from [picked], in the builder.
  Future<void> _start(BuildContext context, AutomationTemplate picked) async {
    final s = context.read<AutomationsCubit>().state;
    final l = context.l10n;
    final draft = templateRequest(
      picked,
      name: templateName(l, picked),
      timeZone: s.timeZone,
      cameras: s.cameras,
    );
    await _open(
      context,
      AutomationEditArgs(
        draft: draft,
        mqtt: s.list?.mqtt ?? false,
        email: s.list?.email ?? false,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AutomationsCubit>();
    return BlocConsumer<AutomationsCubit, AutomationsState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        if (s.effect == AutomationsEffect.failed) {
          showFailure(context, s.failure);
        }
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.automationsTitle)),
        body: ListView(
          key: const Key('automations.list'),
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
            if (s.loading)
              CsSkeleton(height: 280, radius: t.radii.cardBr)
            else if (s.list == null)
              CsEmptyState(
                icon: CsIconsFill.warningCircle,
                title: failureText(l, s.failure),
                actionLabel: l.commonRetry,
                onAction: () => unawaited(cubit.load()),
              )
            else if (s.automations.isEmpty) ...[
              CsEmptyState.empty(
                key: const Key('automations.empty'),
                icon: CsIconsFill.flowArrow,
                title: l.automationsEmpty,
                helper: l.automationsEmptyHelper,
              ),
              // The common rules right here, not a tap away (finding 29);
              // Add has them all.
              CsEntrance(
                child: CsGroup(
                  key: const Key('automations.quick'),
                  children: [
                    for (final tpl in quickTemplates)
                      CsRow(
                        key: Key('automations.quick.${tpl.name}'),
                        icon: _templateIcon(tpl),
                        title: templateName(l, tpl),
                        subtitle: _templateHint(l, tpl),
                        onTap: () => unawaited(_start(context, tpl)),
                      ),
                  ],
                ),
              ),
              const SizedBox(height: CsSpace.s16),
              CsButton.secondary(
                key: const Key('automations.addEmpty'),
                label: l.automationsAdd,
                icon: CsIcons.plus,
                onPressed: () => unawaited(_add(context)),
              ),
              if (phone)
                CsFootnote(
                  l.automationsPhoneNote,
                  key: const Key('automations.phoneNote'),
                  infoKey: const Key('automations.phoneNote.info'),
                  infoTooltip: l.settingsHubOnlyInfo,
                  onInfo: () =>
                      unawaited(showNeedsHub(context, HubOnly.automations)),
                ),
            ] else ...[
              CsEntrance(
                child: CsGroup(
                  children: [
                    for (final a in s.automations)
                      _AutomationRow(
                        automation: a,
                        summary: whenSummary(l, a.trigger, s.cameras),
                        busy: s.pending.contains(a.id),
                        onTap: () => unawaited(
                          _open(
                            context,
                            AutomationEditArgs.edit(
                              a,
                              mqtt: s.list!.mqtt,
                              email: s.list!.email,
                            ),
                          ),
                        ),
                        onChanged: (on) =>
                            unawaited(cubit.setEnabled(a.id, enabled: on)),
                      ),
                  ],
                ),
              ),
              if (phone)
                CsFootnote(
                  l.automationsPhoneNote,
                  key: const Key('automations.phoneNote'),
                  infoKey: const Key('automations.phoneNote.info'),
                  infoTooltip: l.settingsHubOnlyInfo,
                  onInfo: () =>
                      unawaited(showNeedsHub(context, HubOnly.automations)),
                ),
              const SizedBox(height: CsSpace.s24),
              CsButton.secondary(
                key: const Key('automations.add'),
                label: l.automationsAdd,
                icon: CsIcons.plus,
                onPressed: () => unawaited(_add(context)),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// One rule: its name, what sets it off, when it last ran (a failed run in
/// the warning color), and its switch. A tap opens the builder.
class _AutomationRow extends StatelessWidget {
  const _AutomationRow({
    required this.automation,
    required this.summary,
    required this.busy,
    required this.onTap,
    required this.onChanged,
  });

  final Automation automation;
  final String summary;
  final bool busy;
  final VoidCallback onTap;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final a = automation;
    final run = a.lastRun;
    final ran = lastRunLabel(l, run, GetIt.I<AppClock>().now(), locale);
    final failed = run != null && !run.ok;
    return CsPressable(
      key: Key('automations.rule.${a.id}'),
      onTap: onTap,
      pressedScale: 0.985,
      haptic: CsPressHaptic.selection,
      semanticsLabel: joinDot([a.name, summary, ran]),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 72),
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: CsSpace.s16,
            vertical: CsSpace.s12,
          ),
          child: Row(
            children: [
              Container(
                width: 34,
                height: 34,
                decoration: BoxDecoration(
                  color: c.primaryContainer,
                  borderRadius: t.radii.xsBr * 1.4,
                ),
                child: Icon(
                  triggerIcon(a.trigger),
                  size: 19,
                  color: c.onPrimaryContainer,
                ),
              ),
              const SizedBox(width: CsSpace.s16 - 2),
              Expanded(
                child: ExcludeSemantics(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        a.name,
                        style: t.text.body.copyWith(
                          color: a.enabled ? c.ink : c.inkMuted,
                        ),
                      ),
                      Text(summary, style: t.text.caption),
                      Row(
                        children: [
                          if (failed) ...[
                            Icon(
                              CsIconsFill.warningCircle,
                              size: 14,
                              color: c.warning,
                            ),
                            const SizedBox(width: CsSpace.s4),
                          ],
                          Flexible(
                            child: Text(
                              ran,
                              key: Key('automations.ran.${a.id}'),
                              style: t.text.caption.copyWith(
                                color: failed ? c.warning : c.inkMuted,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(width: CsSpace.s8),
              Switch(
                key: Key('automations.switch.${a.id}'),
                value: a.enabled,
                onChanged: busy ? null : onChanged,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The three rules the empty screen offers.
const List<AutomationTemplate> quickTemplates = [
  AutomationTemplate.personAtNight,
  AutomationTemplate.everyoneLeft,
  AutomationTemplate.doorbell,
];

/// A template's name, also the new rule's.
String templateName(AppLocalizations l, AutomationTemplate t) => switch (t) {
  AutomationTemplate.personAtNight => l.automationsTemplatePersonNight,
  AutomationTemplate.everyoneLeft => l.automationsTemplateLeft,
  AutomationTemplate.someoneHome => l.automationsTemplateHome,
  AutomationTemplate.doorbell => l.automationsTemplateDoorbell,
  AutomationTemplate.someoneWalksUp => l.smartLinkingTemplateWalksUp,
  AutomationTemplate.coverCamera => l.smartLinkingTemplateCover,
  AutomationTemplate.insidePrivate => l.smartLinkingTemplatePrivate,
  AutomationTemplate.blank => l.automationsTemplateBlank,
};

String _templateHint(AppLocalizations l, AutomationTemplate t) => switch (t) {
  AutomationTemplate.personAtNight => l.automationsTemplatePersonNightHint,
  AutomationTemplate.everyoneLeft => l.automationsTemplateLeftHint,
  AutomationTemplate.someoneHome => l.automationsTemplateHomeHint,
  AutomationTemplate.doorbell => l.automationsTemplateDoorbellHint,
  AutomationTemplate.someoneWalksUp => l.smartLinkingTemplateWalksUpHint,
  AutomationTemplate.coverCamera => l.smartLinkingTemplateCoverHint,
  AutomationTemplate.insidePrivate => l.smartLinkingTemplatePrivateHint,
  AutomationTemplate.blank => l.automationsTemplateBlankHint,
};

IconData _templateIcon(AutomationTemplate t) => switch (t) {
  AutomationTemplate.personAtNight => CsIconsFill.moonStars,
  AutomationTemplate.everyoneLeft => CsIconsFill.signOut,
  AutomationTemplate.someoneHome => CsIconsFill.houseLine,
  AutomationTemplate.doorbell => CsIconsFill.bellRinging,
  AutomationTemplate.someoneWalksUp => CsIconsFill.personSimpleWalk,
  AutomationTemplate.coverCamera => CsIconsFill.cellSignalSlash,
  AutomationTemplate.insidePrivate => CsIconsFill.eyeSlash,
  AutomationTemplate.blank => CsIconsFill.plus,
};

/// Add → the common rules, and a blank one.
class TemplateSheet extends StatelessWidget {
  const TemplateSheet({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        for (final tpl in AutomationTemplate.values)
          CsRow(
            key: Key('automations.template.${tpl.name}'),
            icon: _templateIcon(tpl),
            title: templateName(l, tpl),
            subtitle: _templateHint(l, tpl),
            onTap: () => Navigator.of(context).pop(tpl),
          ),
      ],
    );
  }
}
