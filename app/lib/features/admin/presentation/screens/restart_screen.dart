import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Restart and reset: restart now (confirmed), the
/// scheduled restart (the camera's maintenance), and a factory reset behind
/// two confirmations: the second says the camera leaves the hub.
class RestartScreen extends StatelessWidget {
  const RestartScreen({required this.cameraId, this.capabilities, super.key});
  final String cameraId;

  /// What the camera has (from the camera settings page); everything when
  /// opened by link.
  final AdminCapabilities? capabilities;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => adminGate(
      context,
      hub,
      title: context.l10n.adminRestartTitle,
      child: BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = RestartCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: RestartView(capabilities: capabilities),
      ),
    ),
  );
}

class RestartView extends StatelessWidget {
  const RestartView({this.capabilities, super.key});
  final AdminCapabilities? capabilities;

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<RestartCubit, AdminState<bool>>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) {
          showAdminEffect(context, s);
          // Reset: the camera left the hub.
          if (s.effect == AdminEffect.reset) context.go(AppRoutes.cameras);
        },
        builder: (context, s) {
          final cubit = context.read<RestartCubit>();
          return AdminPage<bool>(
            title: context.l10n.adminRestartTitle,
            keyPrefix: 'restart',
            state: s,
            canEdit: cubit.canEdit,
            onReload: () => unawaited(cubit.load()),
            unsupportedIcon: CsIcons.power,
            body: (_) => _body(context, editable: cubit.canEdit && !s.busy),
          );
        },
      );

  List<Widget> _body(BuildContext context, {required bool editable}) {
    final l = context.l10n;
    final cubit = context.read<RestartCubit>();
    final caps = capabilities;
    final restart = caps?.restart ?? true;
    final reset = caps?.factoryReset ?? true;
    return [
      CsGroup(
        children: [
          if (restart)
            CsRow(
              key: const Key('restart.now'),
              icon: CsIcons.arrowCounterClockwise,
              title: l.adminRestartNow,
              subtitle: l.adminRestartNowHint,
              showChevron: editable,
              onTap: editable ? () => unawaited(_restart(context)) : null,
            ),
          CsRow(
            key: const Key('restart.scheduled'),
            icon: CsIcons.calendarDots,
            title: l.adminScheduledRestart,
            onTap: () => unawaited(
              context.push(
                SettingsPaths.cameraSection(cubit.cameraId, 'maintenance'),
              ),
            ),
          ),
        ],
      ),
      if (reset && cubit.canEdit) ...[
        const SizedBox(height: CsSpace.s32),
        CsButton.destructive(
          key: const Key('restart.reset'),
          label: l.adminFactoryReset,
          icon: CsIcons.warning,
          onPressed: editable ? () => unawaited(_reset(context)) : null,
        ),
        CsFootnote(l.adminFactoryResetHint),
      ],
    ];
  }

  Future<void> _restart(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<RestartCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.adminRestartConfirm,
      helper: l.adminRestartNowHint,
      confirmLabel: l.adminRestartAction,
      cancelLabel: l.commonCancel,
      destructive: false,
      confirmKey: const Key('restart.confirm'),
    );
    if (ok) await cubit.restart();
  }

  /// Two steps: what's erased, then that it leaves the hub (this phone, in
  /// Phone only).
  Future<void> _reset(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<RestartCubit>();
    final first = await showCsConfirm(
      context,
      title: l.adminResetConfirm1,
      helper: l.adminResetConfirm1Helper,
      confirmLabel: l.adminResetContinue,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('restart.reset.continue'),
    );
    if (!first || !context.mounted) return;
    final second = await showCsConfirm(
      context,
      // Phone only: it leaves this phone, the hub inside the app.
      title: !phoneOnlyActive()
          ? l.adminResetConfirm2
          : onThisComputer()
          ? l.desktopAdminResetConfirm2
          : l.adminResetConfirm2Phone,
      helper: l.adminResetConfirm2Helper,
      confirmLabel: l.adminResetAction,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('restart.reset.confirm'),
    );
    if (second) await cubit.reset();
  }
}
