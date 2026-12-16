import 'dart:async';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/admin/data/firmware_file_picker.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Camera settings → Firmware: its version, a check online (the camera
/// asks Reolink's servers, only when asked, and says so), and a firmware
/// file installed with a confirmation and a warning.
class FirmwareScreen extends StatelessWidget {
  const FirmwareScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => adminGate(
      context,
      hub,
      title: context.l10n.adminFirmwareTitle,
      child: BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = FirmwareCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const FirmwareView(),
      ),
    ),
  );
}

class FirmwareView extends StatelessWidget {
  const FirmwareView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<FirmwareCubit, AdminState<Firmware>>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: showAdminEffect,
        builder: (context, s) {
          final cubit = context.read<FirmwareCubit>();
          return AdminPage<Firmware>(
            title: context.l10n.adminFirmwareTitle,
            keyPrefix: 'firmware',
            state: s,
            canEdit: cubit.canEdit,
            onReload: () => unawaited(cubit.load()),
            unsupportedIcon: CsIcons.cpu,
            body: (f) => _body(context, f, busy: s.busy),
          );
        },
      );

  List<Widget> _body(BuildContext context, Firmware f, {required bool busy}) {
    final l = context.l10n;
    final t = context.cs;
    final cubit = context.read<FirmwareCubit>();
    final edit = cubit.canEdit && !busy;
    final check = f.lastCheck;
    final install = f.installing;
    return [
      CsGroup(
        children: [
          // A version the camera didn't report is left out, like the rows
          // under it.
          if (f.version case final v? when !isBlankValue(v))
            CsRow(
              key: const Key('firmware.version'),
              icon: CsIcons.cpu,
              title: l.adminVersion,
              value: v,
              showChevron: false,
            ),
          if (f.buildDate case final b? when !isBlankValue(b))
            CsRow(
              icon: CsIcons.calendarDots,
              title: l.adminBuild,
              value: b,
              showChevron: false,
            ),
          if (f.hardware case final h? when !isBlankValue(h))
            CsRow(
              icon: CsIcons.identificationCard,
              title: l.adminHardware,
              value: h,
              showChevron: false,
            ),
        ],
      ),
      if (install != null) ...[
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          key: const Key('firmware.installing'),
          children: [
            CsRow(
              icon: install.state == InstallState.failed
                  ? CsIcons.warningCircle
                  : CsIcons.downloadSimple,
              title: switch (install.state) {
                InstallState.sending => l.adminInstallSending,
                InstallState.installing => l.adminInstallInstalling,
                InstallState.failed => l.adminInstallFailed,
              },
              subtitle: install.file,
              destructive: install.state == InstallState.failed,
              showChevron: false,
            ),
          ],
        ),
        if (install.state != InstallState.failed)
          CsFootnote(l.adminInstallRestarts),
      ],
      if (f.onlineCheck) ...[
        const SizedBox(height: CsSpace.s16),
        if (check != null)
          CsGroup(
            key: const Key('firmware.check'),
            children: [
              CsRow(
                icon: switch (check.available) {
                  true => CsIconsFill.arrowCircleUp,
                  false => CsIconsFill.checkCircle,
                  null => CsIcons.question,
                },
                title: switch (check.available) {
                  true =>
                    check.version == null
                        ? l.adminCheckedAvailable
                        : l.adminCheckedVersion(check.version!),
                  false => l.adminCheckedLatest,
                  null => l.adminCheckedUnknown,
                },
                showChevron: false,
              ),
            ],
          ),
        if (cubit.canEdit) ...[
          if (check != null) const SizedBox(height: CsSpace.s12),
          CsButton.secondary(
            key: const Key('firmware.checkOnline'),
            label: l.adminCheckOnline,
            icon: CsIcons.globe,
            loading: busy,
            onPressed: edit ? () => unawaited(cubit.check()) : null,
          ),
          CsFootnote(l.adminCheckWhy),
        ],
      ],
      if (f.upload && cubit.canEdit) ...[
        CsSectionHeader(title: l.adminInstallFile),
        Text(l.adminInstallFileHint, style: t.text.caption),
        const SizedBox(height: CsSpace.s12),
        CsButton.secondary(
          key: const Key('firmware.choose'),
          label: l.adminChooseFile,
          icon: CsIcons.fileArrowUp,
          onPressed: edit && !f.busy
              ? () => unawaited(_install(context))
              : null,
        ),
      ],
    ];
  }

  Future<void> _install(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<FirmwareCubit>();
    final picker = GetIt.I.isRegistered<FirmwareFilePicker>()
        ? GetIt.I<FirmwareFilePicker>()
        : const SystemFirmwareFilePicker();
    final file = await picker.pick();
    if (file == null || !context.mounted) return;
    if (file.bytes.isEmpty || !cubit.takes(file.name)) {
      CsToast.show(context, l.adminInstallBadFile, kind: CsToastKind.error);
      return;
    }
    final ok = await showCsSheet<bool>(
      context,
      title: l.adminInstallTitle,
      builder: (ctx) => FirmwareInstallConfirm(name: file.name),
    );
    if (ok ?? false) await cubit.install(file.name, file.bytes);
  }
}

/// The confirmation: the file, a warning that stands out, Install.
class FirmwareInstallConfirm extends StatelessWidget {
  const FirmwareInstallConfirm({required this.name, super.key});
  final String name;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(name, style: t.text.label),
        const SizedBox(height: CsSpace.s12),
        CsCard(
          key: const Key('firmware.warning'),
          color: t.colors.danger,
          child: Row(
            children: [
              Icon(CsIconsFill.warning, color: t.colors.onDanger, size: 28),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Text(
                  l.adminInstallWarning,
                  style: t.text.label.copyWith(color: t.colors.onDanger),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: CsSpace.s20),
        CsButton.destructive(
          key: const Key('firmware.install'),
          label: l.adminInstallAction,
          onPressed: () => Navigator.of(context).pop(true),
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.ghost(
          key: const Key('firmware.cancel'),
          label: l.commonCancel,
          expand: true,
          onPressed: () => Navigator.of(context).pop(false),
        ),
      ],
    );
  }
}
