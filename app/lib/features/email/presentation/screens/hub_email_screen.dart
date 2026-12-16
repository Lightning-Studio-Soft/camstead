import 'dart:async';

import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/email/presentation/cubit/hub_email_cubit.dart';
import 'package:camstead/features/email/presentation/widgets/delivery_widgets.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Settings → Email: the hub mails alerts itself.
class HubEmailScreen extends StatelessWidget {
  const HubEmailScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (hub.role != HubRole.owner) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.emailHubTitle)),
          body: CsEmptyState(icon: CsIcons.lock, title: l.emailOwnerOnly),
        );
      }
      return BlocProvider(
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
        child: const HubEmailView(),
      );
    },
  );
}

class HubEmailView extends StatelessWidget {
  const HubEmailView({super.key});

  Future<void> _pickTime(
    BuildContext context,
    GuestHours hours, {
    required bool start,
  }) async {
    final cubit = context.read<HubEmailCubit>();
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? hours.start : hours.end),
    );
    if (picked == null) return;
    final hm = formatHm(picked);
    start ? cubit.setTimes(start: hm) : cubit.setTimes(end: hm);
  }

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
        return UnsavedGuard(
          dirty: s.dirty,
          onDiscard: cubit.discard,
          child: Scaffold(
            appBar: CsAppBar(title: Text(l.emailHubTitle)),
            body: ListView(
              key: const Key('hubEmail.list'),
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
                if (s.draft == null && s.loading)
                  CsSkeleton(height: 420, radius: t.radii.cardBr)
                else if (s.unavailable)
                  // Phone only: the hub inside the app runs only while
                  // it's open.
                  CsEmptyState(
                    key: const Key('hubEmail.phoneOnly'),
                    icon: CsIconsFill.envelopeSimple,
                    title: l.settingsHubOnlyBadge,
                    helper: l.emailNeedsHubHint,
                    actionLabel: l.settingsHubOnlySeeHow,
                    onAction: () =>
                        unawaited(showNeedsHub(context, HubOnly.email)),
                  )
                else if (s.draft == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else
                  ..._form(context, cubit, s, s.draft!),
              ],
            ),
          ),
        );
      },
    );
  }

  List<Widget> _form(
    BuildContext context,
    HubEmailCubit cubit,
    HubEmailState s,
    HubEmailRequest d,
  ) {
    final l = context.l10n;
    final t = context.cs;
    final locale = Localizations.localeOf(context).toString();
    final edit = !s.busy;
    final quiet = d.quietHours;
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
        fieldKey: Key('hubEmail.$key.field'),
        obscure: obscure,
        keyboard: keyboard,
        maxLength: 254,
      );
      if (v != null) set(v);
    }

    final cameras = [
      for (final c in s.cameras)
        if (c.capabilities.detections.isNotEmpty) c,
    ];
    final last = s.settings?.lastSentAt;
    return [
      CsEntrance(
        child: CsGroup(
          children: [
            CsSwitchRow(
              key: const Key('hubEmail.enabled'),
              icon: CsIconsFill.envelopeSimple,
              title: l.emailOn,
              // Off until it can send: say what's missing.
              subtitle: !s.complete && !d.enabled
                  ? l.emailHubSetupFirst
                  : l.emailHubSettingsHint,
              value: d.enabled,
              onChanged: edit && (s.complete || d.enabled)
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
              key: const Key('hubEmail.server'),
              icon: CsIconsFill.globe,
              title: l.emailServer,
              value: orNot(d.server),
              onTap: edit
                  ? () => unawaited(
                      text(l.emailServer, d.server, 'server', cubit.setServer),
                    )
                  : null,
            ),
            CsRow(
              key: const Key('hubEmail.port'),
              icon: CsIconsFill.plug,
              title: l.emailPort,
              value: '${d.port}',
              onTap: edit
                  ? () async {
                      final port = await editPort(
                        context,
                        initial: d.port,
                        fieldKey: const Key('hubEmail.port.field'),
                      );
                      if (port != null) cubit.setPort(port);
                    }
                  : null,
            ),
            CsRow(
              key: const Key('hubEmail.username'),
              icon: CsIconsFill.userCircle,
              title: l.emailLogin,
              value: d.username.isEmpty ? l.emailLoginNone : d.username,
              onTap: edit
                  ? () => unawaited(
                      text(
                        l.emailLogin,
                        d.username,
                        'username',
                        cubit.setUsername,
                        keyboard: TextInputType.emailAddress,
                      ),
                    )
                  : null,
            ),
            CsRow(
              key: const Key('hubEmail.password'),
              icon: CsIconsFill.key,
              title: l.emailPassword,
              value: s.hasPassword ? l.emailPasswordSet : l.emailPasswordNotSet,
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
              key: const Key('hubEmail.from'),
              icon: CsIconsFill.at,
              title: l.emailFrom,
              value: orNot(d.from),
              onTap: edit
                  ? () => unawaited(
                      text(
                        l.emailFrom,
                        d.from,
                        'from',
                        cubit.setFrom,
                        keyboard: TextInputType.emailAddress,
                      ),
                    )
                  : null,
            ),
          ],
        ),
      ),
      const SizedBox(height: CsSpace.s16),
      ChoiceChips<String>(
        key: const Key('hubEmail.security'),
        label: l.emailSecurity,
        choices: const [
          SmtpSecurity.tls,
          SmtpSecurity.starttls,
          SmtpSecurity.none,
        ],
        selected: d.security,
        keyPrefix: 'hubEmail.security',
        labelOf: (v) => switch (v) {
          SmtpSecurity.tls => l.emailSecurityTls,
          SmtpSecurity.starttls => l.emailSecurityStarttls,
          _ => l.emailSecurityNone,
        },
        onSelected: edit ? cubit.setSecurity : null,
      ),
      if (d.security == SmtpSecurity.none) ...[
        const SizedBox(height: CsSpace.s8),
        Text(
          l.emailSecurityNoneHelper,
          key: const Key('hubEmail.noneHelper'),
          style: t.text.caption.copyWith(color: t.colors.warning),
        ),
      ],
      CsSectionHeader(title: l.emailSendTo),
      CsEntrance(
        index: 2,
        child: CsGroup(
          children: [
            for (final (i, r) in d.recipients.indexed)
              CsRow(
                key: Key('hubEmail.recipient.$i'),
                icon: CsIconsFill.envelopeSimpleOpen,
                title: r,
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
            if (d.recipients.length < hubEmailMaxRecipients)
              CsRow(
                key: const Key('hubEmail.addRecipient'),
                icon: CsIcons.plus,
                title: l.emailAddRecipient,
                onTap: edit
                    ? () => unawaited(
                        text(
                          l.emailAddRecipient,
                          '',
                          'recipient.new',
                          (v) => cubit.setRecipient(d.recipients.length, v),
                          keyboard: TextInputType.emailAddress,
                        ),
                      )
                    : null,
              ),
          ],
        ),
      ),
      const SizedBox(height: CsSpace.s20),
      ChoiceChips<int>(
        key: const Key('hubEmail.interval'),
        label: l.emailEvery,
        choices: hubEmailIntervals,
        selected: d.intervalSeconds,
        keyPrefix: 'hubEmail.interval',
        labelOf: (v) => intervalLabel(l, v),
        onSelected: edit ? cubit.setInterval : null,
      ),
      const SizedBox(height: CsSpace.s16),
      CsGroup(
        children: [
          CsSwitchRow(
            key: const Key('hubEmail.picture'),
            icon: CsIconsFill.image,
            title: l.emailPicture,
            subtitle: l.emailPictureHelper,
            value: d.picture,
            onChanged: edit ? (on) => cubit.setPicture(on: on) : null,
          ),
          CsSwitchRow(
            key: const Key('hubEmail.quiet'),
            icon: CsIconsFill.moonStars,
            title: l.settingsQuietHours,
            subtitle: l.settingsQuietHoursHelper,
            value: quiet != null,
            onChanged: edit
                ? (on) => unawaited(cubit.setQuietHours(on: on))
                : null,
          ),
        ],
      ),
      if (quiet != null) ...[
        const SizedBox(height: CsSpace.s16),
        Text(l.sharingGuestDays, style: t.text.caption),
        const SizedBox(height: CsSpace.s8),
        Wrap(
          spacing: CsSpace.s8,
          runSpacing: CsSpace.s8,
          children: [
            for (final day in Weekday.values)
              CsChip(
                key: Key('hubEmail.day.${day.name}'),
                label: weekdayShort(day, locale),
                selected: quiet.days.contains(day),
                onTap: edit ? () => cubit.toggleDay(day) : null,
              ),
          ],
        ),
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            CsRow(
              key: const Key('hubEmail.from.time'),
              icon: CsIconsFill.clock,
              title: l.sharingGuestFrom,
              value: hmLabel(quiet.start, locale),
              onTap: edit
                  ? () => unawaited(_pickTime(context, quiet, start: true))
                  : null,
            ),
            CsRow(
              key: const Key('hubEmail.to.time'),
              icon: CsIconsFill.clockCountdown,
              title: l.sharingGuestTo,
              value: hmLabel(quiet.end, locale),
              onTap: edit
                  ? () => unawaited(_pickTime(context, quiet, start: false))
                  : null,
            ),
          ],
        ),
      ],
      if (cameras.isNotEmpty) ...[
        CsSectionHeader(title: l.emailCameras),
        CsGroup(
          children: [
            for (final c in cameras)
              _CameraKinds(camera: c, draft: d, editable: edit),
          ],
        ),
      ],
      CsFootnote(l.emailAwayFootnote),
      if (s.settings?.lastError != null || last != null) ...[
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            if (s.settings?.lastError != null)
              CsRow(
                key: const Key('hubEmail.lastError'),
                icon: CsIconsFill.warningCircle,
                title: l.emailLastFailed,
                subtitle: testFailureText(
                  l,
                  TestOutcome(ok: false, reason: s.settings!.lastError),
                ),
                showChevron: false,
              )
            else
              CsRow(
                key: const Key('hubEmail.lastSent'),
                icon: CsIconsFill.clockCounterClockwise,
                title: l.emailLastSent,
                value: timeAgo(l, last!, GetIt.I<AppClock>().now(), locale),
                showChevron: false,
              ),
          ],
        ),
      ],
      const SizedBox(height: CsSpace.s24),
      SaveAndTest(
        keyPrefix: 'hubEmail',
        dirty: s.dirty,
        saving: s.saving,
        testing: s.testing,
        onSave: () => unawaited(cubit.save()),
        onTest: (s.settings?.server.isEmpty ?? true)
            ? null
            : () => unawaited(cubit.test()),
      ),
    ];
  }
}

/// A camera and the detections it mails; a tap picks them.
class _CameraKinds extends StatelessWidget {
  const _CameraKinds({
    required this.camera,
    required this.draft,
    required this.editable,
  });

  final Camera camera;
  final HubEmailRequest draft;
  final bool editable;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final kinds =
        draft.cameras
            .where((c) => c.cameraId == camera.id)
            .firstOrNull
            ?.kinds ??
        const <String>[];
    return CsRow(
      key: Key('hubEmail.camera.${camera.id}'),
      icon: CsIconsFill.videoCamera,
      title: camera.name,
      subtitle: camera.capabilities.cameraEmail ? l.emailOwnCamera : null,
      value: kinds.isEmpty
          ? l.emailKindsOff
          : kinds.map((k) => kindLabel(l, k)).join(', '),
      onTap: editable
          ? () => unawaited(
              showCsSheet<void>(
                context,
                title: camera.name,
                builder: (_) => BlocProvider.value(
                  value: context.read<HubEmailCubit>(),
                  child: _KindsSheet(camera: camera),
                ),
              ),
            )
          : null,
    );
  }
}

class _KindsSheet extends StatelessWidget {
  const _KindsSheet({required this.camera});
  final Camera camera;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<HubEmailCubit, HubEmailState>(
      builder: (context, s) {
        final cubit = context.read<HubEmailCubit>();
        final kinds =
            s.draft?.cameras
                .where((c) => c.cameraId == camera.id)
                .firstOrNull
                ?.kinds ??
            const <String>[];
        return CsGroup(
          children: [
            for (final kind in camera.capabilities.detections)
              CsSwitchRow(
                key: Key('hubEmail.kind.${camera.id}.$kind'),
                icon: detectionIcon(kind),
                title: kindLabel(l, kind),
                value: kinds.contains(kind),
                onChanged: (on) => cubit.setKinds(camera.id, [
                  for (final k in camera.capabilities.detections)
                    if (k == kind ? on : kinds.contains(k)) k,
                ]),
              ),
          ],
        );
      },
    );
  }
}
