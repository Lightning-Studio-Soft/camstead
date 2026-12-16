import 'dart:async';

import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/email/presentation/widgets/delivery_widgets.dart';
import 'package:camstead/features/ftp/ftp_paths.dart';
import 'package:camstead/features/ftp/presentation/cubit/camera_ftp_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → FTP upload.
class CameraFtpScreen extends StatelessWidget {
  const CameraFtpScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.ftpTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey('ftp.$cameraId'),
        create: (_) {
          final cubit = CameraFtpCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const CameraFtpView(),
      );
    },
  );
}

/// The camera's own uploads to the owner's server: where, how, what and
/// when. While Camstead's cloud recording uses the camera's FTP (its one
/// destination, Phone only), it says so and offers no edit.
class CameraFtpView extends StatelessWidget {
  const CameraFtpView({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocConsumer<CameraFtpCubit, CameraFtpState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        showDeliveryEffect(
          context,
          s.effect,
          failure: s.failure,
          outcome: s.outcome,
          testSent: l.ftpTestSent,
          inUse: l.ftpInUse,
        );
        // Cloud recording took it meanwhile: show it as it is now.
        if (s.failure?.code == 'ftp_in_use') {
          unawaited(context.read<CameraFtpCubit>().load());
        }
      },
      builder: (context, s) {
        final cubit = context.read<CameraFtpCubit>();
        final f = s.view;
        final edit = cubit.canEdit && !s.busy;
        return UnsavedGuard(
          dirty: s.dirty,
          onDiscard: cubit.discard,
          child: Scaffold(
            appBar: CsAppBar(
              title: Text(l.ftpTitle),
              actions: [
                IconButton(
                  key: const Key('ftp.reload'),
                  tooltip: l.commonRetry,
                  icon: const Icon(CsIcons.arrowClockwise),
                  onPressed: s.busy || s.dirty
                      ? null
                      : () => unawaited(cubit.load()),
                ),
              ],
            ),
            body: ListView(
              key: const Key('ftp.list'),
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
                if (f == null && s.loading)
                  CsSkeleton(height: 420, radius: t.radii.cardBr)
                else if (s.unsupported)
                  CsEmptyState(
                    key: const Key('ftp.unsupported'),
                    icon: CsIconsFill.uploadSimple,
                    title: l.ftpUnsupported,
                  )
                else if (f == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else
                  ..._form(context, cubit, s, f, edit),
              ],
            ),
          ),
        );
      },
    );
  }

  List<Widget> _form(
    BuildContext context,
    CameraFtpCubit cubit,
    CameraFtpState s,
    CameraFtp f,
    bool edit,
  ) {
    final l = context.l10n;
    final t = context.cs;
    final cameraId = cubit.cameraId;
    String orNot(String v) => v.isEmpty ? l.emailNotSet : v;
    Future<void> text(
      String title,
      String initial,
      String key,
      void Function(String) set, {
      bool obscure = false,
      int maxLength = 127,
    }) async {
      final v = await editText(
        context,
        title: title,
        initial: initial,
        fieldKey: Key('ftp.$key.field'),
        obscure: obscure,
        maxLength: maxLength,
      );
      if (v != null) set(v);
    }

    // The camera has one FTP destination: Camstead's while a plan uses it.
    // Said in a line, with where to end it, and nothing to edit.
    if (s.inUse) {
      return [
        CsNotice(
          l.ftpCloudRecording,
          key: const Key('ftp.cloudRecording'),
          icon: CsIconsFill.cloudArrowUp,
        ),
        CsGroup(
          children: [
            // Cloud recording is the owner's (the plan builder too).
            CsRow(
              key: const Key('ftp.openCloudRecording'),
              icon: CsIconsFill.cloudArrowUp,
              title: l.cloudRecordingTitle,
              subtitle: l.ftpCloudRecordingHelper,
              onTap: cubit.hub.role == HubRole.owner
                  ? () => unawaited(
                      context.push(CloudRecordingPaths.camera(cameraId)),
                    )
                  : null,
            ),
          ],
        ),
      ];
    }
    return [
      if (!cubit.canEdit)
        CsNotice(l.emailOwnerOnly, key: const Key('ftp.ownerOnly')),
      CsEntrance(
        child: CsGroup(
          children: [
            CsSwitchRow(
              key: const Key('ftp.enabled'),
              icon: CsIconsFill.uploadSimple,
              title: l.ftpOn,
              // Off until it has a server: say so.
              subtitle: f.server.isEmpty && !f.enabled
                  ? l.emailServerFirst
                  : l.ftpHint,
              value: f.active,
              onChanged: edit && (f.server.isNotEmpty || f.enabled)
                  ? (on) => cubit.setEnabled(on: on)
                  : null,
            ),
          ],
        ),
      ),
      CsSectionHeader(title: l.ftpServerSection),
      CsEntrance(
        index: 1,
        child: CsGroup(
          children: [
            CsRow(
              key: const Key('ftp.server'),
              icon: CsIconsFill.hardDrives,
              title: l.emailServer,
              value: orNot(f.server),
              showChevron: edit,
              onTap: edit
                  ? () => unawaited(
                      text(l.emailServer, f.server, 'server', cubit.setServer),
                    )
                  : null,
            ),
            CsRow(
              key: const Key('ftp.port'),
              icon: CsIconsFill.plug,
              title: l.emailPort,
              value: '${f.port}',
              showChevron: edit,
              onTap: edit
                  ? () async {
                      final port = await editPort(
                        context,
                        initial: f.port,
                        fieldKey: const Key('ftp.port.field'),
                      );
                      if (port != null) cubit.setPort(port);
                    }
                  : null,
            ),
            CsSwitchRow(
              key: const Key('ftp.anonymous'),
              icon: CsIconsFill.userCircle,
              title: l.ftpAnonymous,
              value: f.anonymous,
              onChanged: edit ? (on) => cubit.setAnonymous(on: on) : null,
            ),
            if (!f.anonymous) ...[
              CsRow(
                key: const Key('ftp.username'),
                icon: CsIconsFill.user,
                title: l.ftpUser,
                value: orNot(f.username),
                showChevron: edit,
                onTap: edit
                    ? () => unawaited(
                        text(
                          l.ftpUser,
                          f.username,
                          'username',
                          cubit.setUsername,
                        ),
                      )
                    : null,
              ),
              CsRow(
                key: const Key('ftp.password'),
                icon: CsIconsFill.key,
                title: l.emailPassword,
                value: f.hasPassword
                    ? l.emailPasswordSet
                    : l.emailPasswordNotSet,
                showChevron: edit,
                onTap: edit
                    ? () => unawaited(
                        text(
                          l.emailPassword,
                          '',
                          'password',
                          cubit.setPassword,
                          obscure: true,
                        ),
                      )
                    : null,
              ),
            ],
            CsRow(
              key: const Key('ftp.folder'),
              icon: CsIconsFill.folderSimple,
              title: l.ftpFolder,
              value: f.folder.isEmpty ? l.ftpFolderTop : f.folder,
              showChevron: edit,
              onTap: edit
                  ? () => unawaited(
                      text(
                        l.ftpFolder,
                        f.folder,
                        'folder',
                        cubit.setFolder,
                        maxLength: 255,
                      ),
                    )
                  : null,
            ),
          ],
        ),
      ),
      if (f.masked) CsFootnote(l.ftpMasked),
      if (f.securities.length > 1) ...[
        const SizedBox(height: CsSpace.s20),
        ChoiceChips<String>(
          key: const Key('ftp.security'),
          label: l.ftpSecurity,
          choices: f.securities.reversed.toList(),
          selected: f.security,
          keyPrefix: 'ftp.security',
          labelOf: (v) =>
              v == FtpSecurity.ftps ? l.ftpSecurityFtps : l.ftpSecurityFtp,
          onSelected: edit ? cubit.setSecurity : null,
        ),
        if (f.security == FtpSecurity.ftp) ...[
          const SizedBox(height: CsSpace.s8),
          Text(
            l.ftpPlainHelper,
            key: const Key('ftp.plainHelper'),
            style: t.text.caption.copyWith(color: t.colors.warning),
          ),
        ],
      ],
      const SizedBox(height: CsSpace.s16),
      ChoiceChips<String>(
        key: const Key('ftp.transfer'),
        label: l.ftpTransfer,
        choices: const [
          FtpTransfer.auto,
          FtpTransfer.passive,
          FtpTransfer.active,
        ],
        selected: f.transfer,
        keyPrefix: 'ftp.transfer',
        labelOf: (v) => switch (v) {
          FtpTransfer.passive => l.ftpTransferPassive,
          FtpTransfer.active => l.ftpTransferActive,
          _ => l.ftpTransferAuto,
        },
        onSelected: edit ? cubit.setTransfer : null,
      ),
      CsSectionHeader(title: l.ftpUploadSection),
      ChoiceChips<String>(
        key: const Key('ftp.content'),
        label: l.ftpFiles,
        choices: f.contents,
        selected: f.content,
        keyPrefix: 'ftp.content',
        labelOf: (v) => switch (v) {
          FtpContent.video => l.ftpContentVideo,
          FtpContent.pictures => l.ftpContentPictures,
          _ => l.ftpContentBoth,
        },
        onSelected: edit ? cubit.setContent : null,
      ),
      if (f.content != FtpContent.pictures && f.streams.length > 1) ...[
        const SizedBox(height: CsSpace.s16),
        ChoiceChips<String>(
          key: const Key('ftp.stream'),
          label: l.ftpQuality,
          choices: f.streams,
          selected: f.stream,
          keyPrefix: 'ftp.stream',
          labelOf: (v) => v == 'main' ? l.ftpQualityHd : l.ftpQualitySd,
          onSelected: edit ? cubit.setStream : null,
        ),
      ],
      if (f.pictures && f.pictureIntervals.isNotEmpty) ...[
        const SizedBox(height: CsSpace.s16),
        ChoiceChips<int>(
          key: const Key('ftp.pictureInterval'),
          label: l.ftpPictureEvery,
          choices: f.pictureIntervals,
          selected: f.pictureIntervalSeconds,
          keyPrefix: 'ftp.pictureInterval',
          labelOf: (v) => intervalLabel(l, v),
          onSelected: edit ? cubit.setPictureInterval : null,
        ),
      ],
      if (f.schedule.isNotEmpty) ...[
        CsSectionHeader(title: l.ftpUploadFor),
        WeekRows(
          key: const Key('ftp.schedule'),
          weeks: f.schedule,
          keyPrefix: 'ftp.week',
          editable: cubit.canEdit,
          busy: s.busy,
          pathOf: (trigger) => FtpPaths.week(cameraId, trigger),
          onChanged: cubit.setWeek,
        ),
      ],
      if (cubit.canEdit) ...[
        const SizedBox(height: CsSpace.s24),
        SaveAndTest(
          keyPrefix: 'ftp',
          dirty: s.dirty,
          saving: s.saving,
          testing: s.testing,
          onSave: () => unawaited(cubit.save()),
          onTest: f.server.isEmpty ? null : () => unawaited(cubit.test()),
        ),
      ],
    ];
  }
}
