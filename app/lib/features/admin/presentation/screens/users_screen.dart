import 'dart:async';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/cubit/time_p2p_cubits.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_labels.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Camera settings → Users: who can sign in to the camera itself, and
/// "Secure this camera" while the hub uses its factory login.
class UsersScreen extends StatelessWidget {
  const UsersScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => adminGate(
      context,
      hub,
      title: context.l10n.adminUsersTitle,
      child: BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = CameraUsersCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const UsersView(),
      ),
    ),
  );
}

class UsersView extends StatelessWidget {
  const UsersView({super.key});

  @override
  Widget build(BuildContext context) => BlocProvider(
    // Reolink's cloud connection, offered off with Secure (ADR 0043):
    // read only when the card shows (lazy), kept for the page.
    create: (ctx) {
      final users = ctx.read<CameraUsersCubit>();
      final cloud = CloudOfferCubit(users.hub, users.cameraId);
      unawaited(cloud.load());
      return cloud;
    },
    child: BlocConsumer<CameraUsersCubit, AdminState<CameraUsers>>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: showAdminEffect,
      builder: (context, s) {
        final cubit = context.read<CameraUsersCubit>();
        return AdminPage<CameraUsers>(
          title: context.l10n.adminUsersTitle,
          keyPrefix: 'users',
          state: s,
          canEdit: cubit.canEdit,
          onReload: () => unawaited(cubit.load()),
          unsupportedIcon: CsIcons.users,
          body: (u) => _body(context, u, s.busy),
        );
      },
    ),
  );

  List<Widget> _body(BuildContext context, CameraUsers u, bool busy) {
    final l = context.l10n;
    final cubit = context.read<CameraUsersCubit>();
    final edit = cubit.canEdit && !busy;
    // Phone only: the hub is this app, so this phone keeps the password.
    final phone = phoneOnlyActive();
    return [
      if (u.factoryPassword) ...[
        // Secure, then Reolink's cloud off when chosen (ADR 0043).
        BlocBuilder<CloudOfferCubit, CloudOfferState>(
          builder: (_, cloud) {
            final offer = context.read<CloudOfferCubit>();
            return SecureCameraCard(
              busy: busy || cloud.busy,
              phone: phone,
              cloudOff: cubit.canEdit && cloud.offered ? cloud.turnOff : null,
              onCloudOff: (v) => offer.choose(turnOff: v),
              onSecure: cubit.canEdit && !busy
                  ? () => unawaited(_secure(context, cubit, offer))
                  : null,
            );
          },
        ),
        const SizedBox(height: CsSpace.s16),
      ],
      CsGroup(
        key: const Key('users.group'),
        children: [
          for (final user in u.users)
            CsRow(
              key: Key('users.user.${user.name}'),
              icon: user.hub ? CsIcons.lockKey : CsIcons.userCircle,
              title: user.name,
              value: levelLabel(l, user.level),
              subtitle: user.hub
                  ? (u.factoryPassword
                        ? null
                        : (!phone
                              ? l.adminSecuredNote
                              : PlatformCaps.current.desktop
                              ? l.desktopAdminSecuredNote
                              : l.adminSecuredNotePhone))
                  : (u.keeps(user) ? l.adminOnlyAdmin : null),
              showChevron: edit && !u.keeps(user),
              onTap: edit && !u.keeps(user)
                  ? () => unawaited(_userActions(context, u, user))
                  : null,
            ),
        ],
      ),
      CsFootnote(l.adminPasswordsHidden),
      if (cubit.canEdit) ...[
        const SizedBox(height: CsSpace.s24),
        CsButton.secondary(
          key: const Key('users.add'),
          label: l.adminAddUser,
          icon: CsIcons.userPlus,
          onPressed: edit ? () => unawaited(_add(context, u)) : null,
        ),
      ],
    ];
  }

  /// The password first; Reolink's cloud off after it, when chosen.
  Future<void> _secure(
    BuildContext context,
    CameraUsersCubit users,
    CloudOfferCubit cloud,
  ) async {
    if (!await users.secure()) return;
    final off = await cloud.afterSecure();
    if (!context.mounted) return;
    if (off) {
      CsToast.show(
        context,
        context.l10n.timeP2pSecureCloudDone,
        kind: CsToastKind.success,
      );
    } else if (cloud.state.failure case final f?) {
      showAdminFailure(context, f);
    }
  }

  Future<void> _add(BuildContext context, CameraUsers u) async {
    final cubit = context.read<CameraUsersCubit>();
    final user = await showCsSheet<NewCameraUser>(
      context,
      title: context.l10n.adminAddUserTitle,
      builder: (_) => NewUserForm(users: u),
    );
    if (user != null) await cubit.add(user);
  }

  Future<void> _userActions(
    BuildContext context,
    CameraUsers u,
    CameraUser user,
  ) async {
    final l = context.l10n;
    final cubit = context.read<CameraUsersCubit>();
    final action = await showCsSheet<String>(
      context,
      title: user.name,
      builder: (ctx) => CsGroup(
        children: [
          CsRow(
            key: const Key('users.action.password'),
            icon: CsIcons.password,
            title: l.adminNewPassword,
            onTap: () => Navigator.of(ctx).pop('password'),
          ),
          CsRow(
            key: const Key('users.action.delete'),
            icon: CsIcons.trash,
            title: l.adminDeleteUser,
            destructive: true,
            showChevron: false,
            onTap: () => Navigator.of(ctx).pop('delete'),
          ),
        ],
      ),
    );
    if (!context.mounted) return;
    switch (action) {
      case 'password':
        final password = await showCsTextSheet(
          context,
          title: l.adminPasswordTitle(user.name),
          label: l.adminPassword,
          actionLabel: l.commonSave,
          obscure: true,
          capitalization: TextCapitalization.none,
          maxLength: u.passwordLength.max,
          fieldKey: const Key('users.password.field'),
          actionKey: const Key('users.password.save'),
        );
        if (password == null || !context.mounted) return;
        if (u.passwordProblem(password) != null) {
          CsToast.show(
            context,
            l.adminPasswordProblem(u.passwordLength.min, u.passwordLength.max),
            kind: CsToastKind.warning,
          );
          return;
        }
        await cubit.setPassword(user.name, password);
      case 'delete':
        final ok = await showCsConfirm(
          context,
          title: l.adminDeleteUserTitle(user.name),
          helper: l.adminDeleteUserHelper,
          confirmLabel: l.adminDeleteUser,
          cancelLabel: l.commonCancel,
          confirmKey: const Key('users.delete.confirm'),
        );
        if (ok) await cubit.delete(user.name);
    }
  }
}
