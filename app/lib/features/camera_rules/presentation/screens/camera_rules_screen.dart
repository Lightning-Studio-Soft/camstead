import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/camera_rules/presentation/cubit/camera_rules_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Camera settings → Camera's own rules (ADR 0042): the "when this, do
/// that" rules a camera keeps itself (made in its maker's app), each with
/// its switch. What they do can't be read, so they're only switched here;
/// the hub's own automations do the rest.
class CameraRulesScreen extends StatelessWidget {
  const CameraRulesScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.cameraRulesTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = CameraRulesCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const CameraRulesView(),
      );
    },
  );
}

class CameraRulesView extends StatelessWidget {
  const CameraRulesView({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<CameraRulesCubit>();
    return BlocConsumer<CameraRulesCubit, CameraRulesState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        CameraRulesEffect.failed => showFailure(context, s.failure),
        CameraRulesEffect.switched || null => null,
      },
      builder: (context, s) {
        final rules = s.rules;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.cameraRulesTitle)),
          body: ListView(
            key: const Key('cameraRules.list'),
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
              CsNotice(
                cubit.canSwitch ? l.cameraRulesNotice : l.cameraRulesReadOnly,
                icon: cubit.canSwitch ? CsIcons.info : null,
                key: const Key('cameraRules.notice'),
              ),
              if (s.loading && rules == null)
                CsSkeleton(height: 160, radius: t.radii.cardBr)
              else if (rules == null)
                CsEmptyState(
                  icon: CsIconsFill.warningCircle,
                  title: failureText(l, s.failure),
                  actionLabel: l.commonRetry,
                  onAction: () => unawaited(cubit.load()),
                )
              else if (rules.rules.isEmpty)
                CsEmptyState(
                  key: const Key('cameraRules.empty'),
                  icon: CsIconsFill.flowArrow,
                  title: l.cameraRulesEmpty,
                  helper: l.cameraRulesEmptyHelper,
                )
              else
                CsEntrance(
                  child: CsGroup(
                    children: [
                      for (final r in rules.rules)
                        CsSwitchRow(
                          key: Key('cameraRules.rule.${r.id}'),
                          icon: CsIconsFill.flowArrow,
                          title: r.name,
                          subtitle: s.pending.contains(r.id)
                              ? l.cameraRulesSaving
                              : null,
                          value: r.enabled,
                          onChanged:
                              cubit.canSwitch && !s.pending.contains(r.id)
                              ? (on) => unawaited(
                                  cubit.setEnabled(r.id, enabled: on),
                                )
                              : null,
                        ),
                    ],
                  ),
                ),
            ],
          ),
        );
      },
    );
  }
}
