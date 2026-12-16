import 'dart:async';

import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/email/email_paths.dart';
import 'package:camstead/features/email/presentation/cubit/camera_email_cubit.dart';
import 'package:camstead/features/email/presentation/cubit/hub_email_cubit.dart';
import 'package:camstead/features/email/presentation/widgets/delivery_widgets.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Email alerts. A camera that mails by itself shows its
/// own email ([CameraEmailView]); any other camera mails through the hub
/// ([HubCameraEmailView]), except in Phone only, where the hub inside the
/// app runs only while it's open: it says so.
class CameraEmailScreen extends StatelessWidget {
  const CameraEmailScreen({required this.cameraId, this.camera, super.key});
  final String cameraId;

  /// What the camera settings page had (else it's read).
  final Camera? camera;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.emailTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      final known = camera;
      if (known != null) return _forCamera(hub, known);
      return _CameraLoader(
        key: ObjectKey(hub),
        hub: hub,
        cameraId: cameraId,
        builder: (c) => _forCamera(hub, c),
      );
    },
  );

  Widget _forCamera(HubRepository hub, Camera c) {
    if (c.capabilities.cameraEmail) {
      return BlocProvider(
        key: ValueKey('email.$cameraId'),
        create: (_) {
          final cubit = CameraEmailCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: CameraEmailView(camera: c),
      );
    }
    if (phoneOnly()) return const PhoneOnlyEmailView();
    return BlocProvider(
      key: ValueKey('hubEmail.$cameraId'),
      create: (_) {
        final cubit = HubEmailCubit(
          hub,
          timeZone: GetIt.I.isRegistered<LocalTimeZone>()
              ? GetIt.I<LocalTimeZone>()
              : null,
        );
        unawaited(cubit.load());
        return cubit;
      },
      child: HubCameraEmailView(camera: c),
    );
  }
}

/// Reads the camera once (a link with no camera), with Retry if that fails.
class _CameraLoader extends StatefulWidget {
  const _CameraLoader({
    required this.hub,
    required this.cameraId,
    required this.builder,
    super.key,
  });
  final HubRepository hub;
  final String cameraId;
  final Widget Function(Camera camera) builder;

  @override
  State<_CameraLoader> createState() => _CameraLoaderState();
}

class _CameraLoaderState extends State<_CameraLoader> {
  late Future<Result<Camera>> _camera = widget.hub.camera(widget.cameraId);

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return FutureBuilder<Result<Camera>>(
      future: _camera,
      builder: (context, snap) {
        final c = snap.data?.valueOrNull;
        if (c != null) return widget.builder(c);
        return Scaffold(
          appBar: CsAppBar(title: Text(l.emailTitle)),
          body: snap.connectionState == ConnectionState.done
              ? CsEmptyState(
                  icon: CsIconsFill.videoCamera,
                  title: failureText(l, snap.data?.failureOrNull),
                  actionLabel: l.commonRetry,
                  onAction: () => setState(
                    () => _camera = widget.hub.camera(widget.cameraId),
                  ),
                )
              : const Center(child: CircularProgressIndicator()),
        );
      },
    );
  }
}

/// Phone only: a camera that can't mail by itself has no way to.
class PhoneOnlyEmailView extends StatelessWidget {
  const PhoneOnlyEmailView({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Scaffold(
      appBar: CsAppBar(title: Text(l.emailTitle)),
      body: CsEmptyState(
        key: const Key('email.phoneOnly'),
        icon: CsIconsFill.envelopeSimple,
        title: l.settingsHubOnlyBadge,
        helper: l.emailNeedsHubHint,
        // The sheet: why, and the ways to get a hub.
        actionLabel: l.settingsHubOnlySeeHow,
        onAction: () => unawaited(showNeedsHub(context, HubOnly.email)),
      ),
    );
  }
}

/// The camera's own email: server, login, recipients, attachment, how
/// often, and which detections mail when.
class CameraEmailView extends StatelessWidget {
  const CameraEmailView({required this.camera, super.key});
  final Camera camera;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocConsumer<CameraEmailCubit, CameraEmailState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => showDeliveryEffect(
        context,
        s.effect,
        failure: s.failure,
        outcome: s.outcome,
        testSent: l.emailTestSent,
      ),
      builder: (context, s) {
        final cubit = context.read<CameraEmailCubit>();
        final e = s.view;
        final edit = cubit.canEdit && !s.busy;
        return UnsavedGuard(
          dirty: s.dirty,
          onDiscard: cubit.discard,
          child: Scaffold(
            appBar: CsAppBar(
              title: Text(l.emailTitle),
              actions: [
                IconButton(
                  key: const Key('email.reload'),
                  tooltip: l.commonRetry,
                  icon: const Icon(CsIcons.arrowClockwise),
                  onPressed: s.busy || s.dirty
                      ? null
                      : () => unawaited(cubit.load()),
                ),
              ],
            ),
            body: ListView(
              key: const Key('email.list'),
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
                if (e == null && s.loading)
                  CsSkeleton(height: 420, radius: t.radii.cardBr)
                else if (s.unsupported)
                  CsEmptyState(
                    key: const Key('email.unsupported'),
                    icon: CsIconsFill.envelopeSimple,
                    title: l.emailUnsupported,
                  )
                else if (e == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else
                  ..._form(context, cubit, s, e, edit),
              ],
            ),
          ),
        );
      },
    );
  }

  List<Widget> _form(
    BuildContext context,
    CameraEmailCubit cubit,
    CameraEmailState s,
    CameraEmail e,
    bool edit,
  ) {
    final l = context.l10n;
    String orNot(String v) => v.isEmpty ? l.emailNotSet : v;
    Future<void> text(
      String title,
      String initial,
      String key,
      void Function(String) set, {
      bool obscure = false,
      TextInputType keyboard = TextInputType.text,
    }) async {
      final v = await editText(
        context,
        title: title,
        initial: initial,
        fieldKey: Key('email.$key.field'),
        obscure: obscure,
        keyboard: keyboard,
      );
      if (v != null) set(v);
    }

    return [
      if (!cubit.canEdit)
        CsNotice(l.emailOwnerOnly, key: const Key('email.ownerOnly')),
      CsEntrance(
        child: CsGroup(
          children: [
            CsSwitchRow(
              key: const Key('email.enabled'),
              icon: CsIconsFill.envelopeSimple,
              title: l.emailOn,
              // Off until it has a server: say so.
              subtitle: e.server.isEmpty && !e.enabled
                  ? l.emailServerFirst
                  : l.emailHint,
              value: e.active,
              onChanged: edit && (e.server.isNotEmpty || e.enabled)
                  ? (on) => cubit.setEnabled(on: on)
                  : null,
            ),
          ],
        ),
      ),
      CsSectionHeader(title: l.emailServerSection),
      CsEntrance(
        index: 1,
        child: CsGroup(
          children: [
            CsRow(
              key: const Key('email.server'),
              icon: CsIconsFill.globe,
              title: l.emailServer,
              value: orNot(e.server),
              showChevron: edit,
              onTap: edit
                  ? () => unawaited(
                      text(l.emailServer, e.server, 'server', cubit.setServer),
                    )
                  : null,
            ),
            CsRow(
              key: const Key('email.port'),
              icon: CsIconsFill.plug,
              title: l.emailPort,
              value: '${e.port}',
              showChevron: edit,
              onTap: edit
                  ? () async {
                      final port = await editPort(
                        context,
                        initial: e.port,
                        fieldKey: const Key('email.port.field'),
                      );
                      if (port != null) cubit.setPort(port);
                    }
                  : null,
            ),
            CsSwitchRow(
              key: const Key('email.tls'),
              icon: CsIconsFill.lockKey,
              title: l.emailEncrypted,
              subtitle: l.emailEncryptedHelper,
              value: e.tls,
              onChanged: edit ? (on) => cubit.setTls(on: on) : null,
            ),
            CsRow(
              key: const Key('email.username'),
              icon: CsIconsFill.at,
              title: l.emailSender,
              value: orNot(e.username),
              showChevron: edit,
              onTap: edit
                  ? () => unawaited(
                      text(
                        l.emailSender,
                        e.username,
                        'username',
                        cubit.setUsername,
                        keyboard: TextInputType.emailAddress,
                      ),
                    )
                  : null,
            ),
            CsRow(
              key: const Key('email.password'),
              icon: CsIconsFill.key,
              title: l.emailPassword,
              value: e.hasPassword ? l.emailPasswordSet : l.emailPasswordNotSet,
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
            CsRow(
              key: const Key('email.senderName'),
              icon: CsIconsFill.identificationBadge,
              title: l.emailSenderName,
              value: orNot(e.senderName),
              showChevron: edit,
              onTap: edit
                  ? () => unawaited(
                      text(
                        l.emailSenderName,
                        e.senderName,
                        'senderName',
                        cubit.setSenderName,
                      ),
                    )
                  : null,
            ),
          ],
        ),
      ),
      if (e.masked) CsFootnote(l.emailMasked),
      CsSectionHeader(title: l.emailSendTo),
      CsEntrance(
        index: 2,
        child: CsGroup(
          children: [
            for (final (i, r) in e.recipients.indexed)
              CsRow(
                key: Key('email.recipient.$i'),
                icon: CsIconsFill.envelopeSimpleOpen,
                title: l.emailRecipient(i + 1),
                value: r.isEmpty ? l.emailAdd : r,
                showChevron: edit,
                onTap: edit
                    ? () => unawaited(
                        text(
                          l.emailRecipient(i + 1),
                          r,
                          'recipient.$i',
                          (v) => cubit.setRecipient(i, v),
                          keyboard: TextInputType.emailAddress,
                        ),
                      )
                    : null,
              ),
          ],
        ),
      ),
      const SizedBox(height: CsSpace.s20),
      ChoiceChips<String>(
        key: const Key('email.attachment'),
        label: l.emailAttach,
        choices: e.attachments,
        selected: e.attachment,
        keyPrefix: 'email.attachment',
        labelOf: (a) => switch (a) {
          EmailAttachment.picture => l.emailAttachPicture,
          EmailAttachment.video => l.emailAttachVideo,
          _ => l.emailAttachNone,
        },
        onSelected: edit ? cubit.setAttachment : null,
      ),
      const SizedBox(height: CsSpace.s16),
      ChoiceChips<int>(
        key: const Key('email.interval'),
        label: l.emailEvery,
        choices: e.intervals,
        selected: e.intervalSeconds,
        keyPrefix: 'email.interval',
        labelOf: (s) => intervalLabel(l, s),
        onSelected: edit ? cubit.setInterval : null,
      ),
      if (e.schedule.isNotEmpty) ...[
        CsSectionHeader(title: l.emailMailFor),
        WeekRows(
          key: const Key('email.schedule'),
          weeks: e.schedule,
          keyPrefix: 'email.week',
          editable: cubit.canEdit,
          busy: s.busy,
          pathOf: (trigger) => EmailPaths.week(camera.id, trigger),
          onChanged: cubit.setWeek,
        ),
      ],
      if (cubit.canEdit) ...[
        const SizedBox(height: CsSpace.s24),
        SaveAndTest(
          keyPrefix: 'email',
          dirty: s.dirty,
          saving: s.saving,
          testing: s.testing,
          onSave: () => unawaited(cubit.save()),
          onTest: e.server.isEmpty ? null : () => unawaited(cubit.test()),
        ),
      ],
    ];
  }
}

/// A camera without email of its own: which of its detections the hub
/// mails, and the hub's mail server (Settings → Email).
class HubCameraEmailView extends StatelessWidget {
  const HubCameraEmailView({required this.camera, super.key});
  final Camera camera;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocConsumer<HubEmailCubit, HubEmailState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => showDeliveryEffect(
        context,
        s.effect,
        failure: s.failure,
        outcome: s.outcome,
        testSent: l.emailTestSent,
      ),
      builder: (context, s) {
        final cubit = context.read<HubEmailCubit>();
        final d = s.draft;
        final edit = cubit.canEdit && !s.busy;
        final kinds = d == null
            ? const <String>[]
            : d.cameras
                      .where((c) => c.cameraId == camera.id)
                      .firstOrNull
                      ?.kinds ??
                  const <String>[];
        final serverValue = switch (s.settings) {
          null => '',
          final h when h.server.isEmpty => l.emailHubServerNotSet,
          final h when !h.enabled => l.emailHubServerOff,
          final h => h.server,
        };
        return UnsavedGuard(
          dirty: s.dirty,
          onDiscard: cubit.discard,
          child: Scaffold(
            appBar: CsAppBar(title: Text(l.emailTitle)),
            body: ListView(
              key: const Key('email.hub.list'),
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
                if (d == null && s.loading)
                  CsSkeleton(height: 320, radius: t.radii.cardBr)
                else if (s.failure?.kind == FailureKind.forbidden ||
                    !cubit.canEdit)
                  CsEmptyState(
                    key: const Key('email.hub.ownerOnly'),
                    icon: CsIcons.lock,
                    title: l.emailOwnerOnly,
                  )
                else if (d == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else ...[
                  CsSectionHeader(title: l.emailForThisCamera),
                  CsEntrance(
                    child: CsGroup(
                      children: [
                        // The hub mails detections: none, nothing to mail.
                        if (camera.capabilities.detections.isEmpty)
                          CsRow(
                            key: const Key('email.hub.noDetections'),
                            icon: CsIcons.scan,
                            title: l.emailNoDetections,
                            showChevron: false,
                          ),
                        for (final kind in camera.capabilities.detections)
                          CsSwitchRow(
                            key: Key('email.hub.kind.$kind'),
                            icon: detectionIcon(kind),
                            title: kindLabel(l, kind),
                            value: kinds.contains(kind),
                            onChanged: edit
                                ? (on) => cubit.setKinds(camera.id, [
                                    for (final k
                                        in camera.capabilities.detections)
                                      if (k == kind ? on : kinds.contains(k)) k,
                                  ])
                                : null,
                          ),
                      ],
                    ),
                  ),
                  const SizedBox(height: CsSpace.s16),
                  CsEntrance(
                    index: 1,
                    child: CsGroup(
                      children: [
                        CsRow(
                          key: const Key('email.hub.server'),
                          icon: CsIconsFill.houseLine,
                          title: l.emailHubServer,
                          subtitle: l.emailHubHint,
                          value: serverValue,
                          onTap: () => unawaited(context.push(EmailPaths.hub)),
                        ),
                      ],
                    ),
                  ),
                  CsFootnote(l.emailAwayFootnote),
                  const SizedBox(height: CsSpace.s24),
                  CsButton(
                    key: const Key('email.hub.save'),
                    label: l.commonSave,
                    loading: s.saving,
                    onPressed: s.dirty && !s.busy
                        ? () => unawaited(cubit.save())
                        : null,
                  ),
                ],
              ],
            ),
          ),
        );
      },
    );
  }
}
