import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/settings/presentation/cubit/away_access_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// "Away from home" (ADR 0014). [setup]: the owner's first visit right after
/// pairing a hub, which continues to the cameras; otherwise Settings → Hub.
class AwayAccessScreen extends StatelessWidget {
  const AwayAccessScreen({this.setup = false, super.key});

  final bool setup;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<AwayAccessCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: AwayAccessView(setup: setup),
    ),
  );
}

class AwayAccessView extends StatelessWidget {
  const AwayAccessView({this.setup = false, super.key});

  final bool setup;

  Future<void> _editUrl(BuildContext context, AwayAccessState s) async {
    final l = context.l10n;
    final cubit = context.read<AwayAccessCubit>();
    final url = await showCsTextSheet(
      context,
      title: l.settingsAwayCustom,
      label: l.settingsAwayCustomField,
      actionLabel: l.commonDone,
      initial: s.url.isEmpty ? 'https://' : s.url,
      capitalization: TextCapitalization.none,
      keyboardType: TextInputType.url,
      fieldKey: const Key('away.urlField'),
      actionKey: const Key('away.urlDone'),
    );
    if (url != null) cubit.setUrl(url);
  }

  /// Home only asks first, unless the hub is Home only already: it stops
  /// watching and alerts from outside. Cancel keeps the current choice.
  Future<void> _choose(
    BuildContext context,
    AwayAccessState s,
    CloudMode mode,
  ) async {
    final cubit = context.read<AwayAccessCubit>();
    final asks =
        mode == CloudMode.off &&
        s.mode != CloudMode.off &&
        s.settings?.mode != CloudMode.off;
    if (asks) {
      final l = context.l10n;
      final ok = await showCsConfirm(
        context,
        title: l.settingsAwayOffConfirm,
        helper: l.settingsAwayOffConfirmHelper,
        confirmLabel: l.settingsAwayOff,
        cancelLabel: l.commonCancel,
        confirmKey: const Key('away.offConfirm'),
      );
      if (!ok || !context.mounted) return;
    }
    cubit.choose(mode);
  }

  Future<void> _save(BuildContext context) async {
    final cubit = context.read<AwayAccessCubit>();
    final ok = await cubit.save();
    if (ok && setup && context.mounted) context.go(AppRoutes.cameras);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return BlocConsumer<AwayAccessCubit, AwayAccessState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        AwayAccessEffect.saved when !setup => CsToast.show(
          context,
          l.settingsAwaySaved,
          kind: CsToastKind.success,
        ),
        AwayAccessEffect.failed => showFailure(context, s.failure),
        _ => null,
      },
      builder: (context, s) {
        Widget option(
          CloudMode mode, {
          required IconData icon,
          required String title,
          required String subtitle,
          VoidCallback? onTap,
        }) {
          final selected = s.mode == mode;
          return CsRow(
            key: Key('away.${mode.name}'),
            icon: icon,
            title: title,
            subtitle: subtitle,
            showChevron: false,
            trailing: AnimatedSwitcher(
              duration: CsMotion.of(context, CsMotion.fast),
              child: selected
                  ? Icon(
                      CsIconsFill.checkCircle,
                      key: const ValueKey('on'),
                      color: t.colors.primary,
                    )
                  : const SizedBox.square(
                      key: ValueKey('off'),
                      dimension: CsSpace.s24,
                    ),
            ),
            onTap: s.locked || s.loading
                ? null
                : onTap ?? () => unawaited(_choose(context, s, mode)),
          );
        }

        final status = s.settings;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.settingsAway)),
          body: ListView(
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
              Text(
                l.settingsAwayIntro,
                style: t.text.body.copyWith(color: t.colors.inkMuted),
              ),
              const SizedBox(height: CsSpace.s16),
              if (s.loading)
                CsSkeleton(height: 220, radius: t.radii.cardBr)
              else ...[
                CsGroup(
                  children: [
                    option(
                      CloudMode.camstead,
                      icon: CsIconsFill.cloud,
                      title: l.settingsAwayCamstead,
                      subtitle: l.settingsAwayCamsteadHelper,
                    ),
                    option(
                      CloudMode.off,
                      icon: CsIconsFill.house,
                      title: l.settingsAwayOff,
                      subtitle: l.settingsAwayOffHelper,
                    ),
                    option(
                      CloudMode.custom,
                      icon: CsIconsFill.hardDrives,
                      title: l.settingsAwayCustom,
                      subtitle: s.url.isNotEmpty
                          ? Uri.tryParse(s.url)?.host ?? s.url
                          : l.settingsAwayCustomHelper,
                      onTap: () => unawaited(_editUrl(context, s)),
                    ),
                  ],
                ),
                if (s.locked)
                  CsFootnote(l.settingsAwayLocked)
                else if (status != null &&
                    status.chosen &&
                    status.mode == s.mode &&
                    status.mode != CloudMode.off)
                  CsFootnote(
                    status.status == CloudStatus.online
                        ? l.settingsAwayOnline
                        : l.settingsAwayConnecting,
                  ),
              ],
              const SizedBox(height: CsSpace.s24),
              CsButton(
                key: Key(setup ? 'away.continue' : 'away.save'),
                label: setup ? l.commonContinue : l.commonSave,
                loading: s.saving,
                onPressed: s.canSave ? () => unawaited(_save(context)) : null,
              ),
            ],
          ),
        );
      },
    );
  }
}
