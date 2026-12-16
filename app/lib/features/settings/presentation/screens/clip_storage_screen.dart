import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/settings/domain/bucket_provider.dart';
import 'package:camstead/features/settings/presentation/cubit/clip_storage_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class ClipStorageScreen extends StatelessWidget {
  const ClipStorageScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<ClipStorageCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: const ClipStorageView(),
    ),
  );
}

const _retentionChoices = [7, 14, 30, 90, 365];
const _hubChoices = [0, 1, 2, 7, 30];
const _keepFreeChoices = [5, 10, 20];

/// Settings → Clip storage: where clips go and how long they stay.
class ClipStorageView extends StatelessWidget {
  const ClipStorageView({super.key});

  Future<void> _edit(
    BuildContext context, {
    required String title,
    required String initial,
    required void Function(String) onSaved,
    required Key fieldKey,
    bool obscure = false,
  }) async {
    final l = context.l10n;
    final value = await showCsTextSheet(
      context,
      title: title,
      label: title,
      actionLabel: l.commonDone,
      initial: initial,
      capitalization: TextCapitalization.none,
      keyboardType: TextInputType.url,
      obscure: obscure,
      fieldKey: fieldKey,
      actionKey: const Key('storage.fieldDone'),
    );
    if (value != null) onSaved(value);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<ClipStorageCubit>();
    return BlocConsumer<ClipStorageCubit, ClipStorageState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        ClipStorageEffect.saved => CsToast.show(
          context,
          l.settingsStorageSaved,
          kind: CsToastKind.success,
        ),
        ClipStorageEffect.unreachable => CsToast.show(
          context,
          l.settingsStorageUnreachable,
          kind: CsToastKind.error,
        ),
        ClipStorageEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) {
        final draft = s.draft;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.settingsClipStorage)),
          body: ListView(
            key: const Key('storage.list'),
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
              if (draft == null)
                CsSkeleton(height: 320, radius: t.radii.cardBr)
              else ...[
                if (s.disk case final disk?) ...[
                  _Disk(disk: disk),
                  const SizedBox(height: CsSpace.s20),
                ],
                Text(l.settingsStorageSaveTo, style: t.text.caption),
                const SizedBox(height: CsSpace.s8),
                CsSegmented<TargetKind>(
                  key: const Key('storage.kind'),
                  segments: [
                    CsSegment(
                      value: TargetKind.hub,
                      label: l.settingsStorageHub,
                      icon: CsIconsFill.hardDrive,
                      key: const Key('storage.kind.hub'),
                    ),
                    CsSegment(
                      value: TargetKind.folder,
                      label: l.settingsStorageFolder,
                      icon: CsIconsFill.folder,
                      key: const Key('storage.kind.folder'),
                    ),
                    CsSegment(
                      value: TargetKind.bucket,
                      label: l.settingsStorageBucket,
                      icon: CsIconsFill.cloud,
                      key: const Key('storage.kind.bucket'),
                    ),
                  ],
                  selected: s.kind,
                  onChanged: cubit.setKind,
                ),
                const SizedBox(height: CsSpace.s8),
                Text(switch (s.kind) {
                  TargetKind.hub => l.settingsStorageHubHelper,
                  TargetKind.folder => l.settingsStorageFolderHelper,
                  TargetKind.bucket => l.settingsStorageBucketHelper,
                }, style: t.text.caption.copyWith(color: t.colors.inkMuted)),
                const SizedBox(height: CsSpace.s16),
                ..._target(context, draft.target, s.provider, cubit),
                CsSectionHeader(title: l.settingsStorageKeep),
                _Days(
                  label: l.settingsStorageDeleteAfter,
                  choices: _retentionChoices,
                  selected: draft.retentionDays,
                  keyPrefix: 'storage.retention',
                  onSelected: cubit.setRetention,
                ),
                if (s.kind != TargetKind.hub) ...[
                  const SizedBox(height: CsSpace.s16),
                  _Days(
                    label: l.settingsStorageHubCopy,
                    choices: _hubChoices,
                    selected: draft.hubDays,
                    keyPrefix: 'storage.hubDays',
                    zeroLabel: l.settingsStorageUntilCopied,
                    onSelected: cubit.setHubDays,
                  ),
                  const SizedBox(height: CsSpace.s8),
                  Text(
                    l.settingsStorageHubCopyHelper,
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
                ],
                const SizedBox(height: CsSpace.s16),
                Text(l.settingsStorageWhenFull, style: t.text.caption),
                const SizedBox(height: CsSpace.s8),
                Wrap(
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [
                    for (final (w, label) in [
                      (WhenFull.deleteOldest, l.settingsStorageDeleteOldest),
                      (WhenFull.stopRecording, l.settingsStorageStopRecording),
                    ])
                      CsChip(
                        key: Key('storage.whenFull.${w.wire}'),
                        label: label,
                        selected: draft.whenFull == w,
                        onTap: () => cubit.setWhenFull(w),
                      ),
                  ],
                ),
                const SizedBox(height: CsSpace.s16),
                Text(l.settingsStorageKeepFree, style: t.text.caption),
                const SizedBox(height: CsSpace.s8),
                Wrap(
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [
                    for (final p in {
                      ..._keepFreeChoices,
                      draft.keepFreePercent,
                    }.toList()..sort())
                      CsChip(
                        key: Key('storage.keepFree.$p'),
                        label: l.settingsStoragePercent(p),
                        selected: draft.keepFreePercent == p,
                        onTap: () => cubit.setKeepFree(p),
                      ),
                  ],
                ),
                const SizedBox(height: CsSpace.s8),
                Text(
                  l.settingsStorageNeverSaved,
                  style: t.text.caption.copyWith(color: t.colors.inkMuted),
                ),
                // The hub's own words are for logs (contracts/hub-api.md).
                if (s.problem != null) ...[
                  const SizedBox(height: CsSpace.s16),
                  Text(
                    l.settingsStorageCheck,
                    key: const Key('storage.problem'),
                    style: t.text.caption.copyWith(color: t.colors.danger),
                  ),
                ],
                const SizedBox(height: CsSpace.s24),
                CsButton(
                  key: const Key('storage.save'),
                  label: l.commonSave,
                  loading: s.busy,
                  onPressed: s.dirty && s.ready && !s.busy
                      ? () => unawaited(cubit.save())
                      : null,
                ),
                if (s.saved?.status case final status?
                    when s.saved?.target == draft.target)
                  _Status(status: status),
              ],
            ],
          ),
        );
      },
    );
  }

  List<Widget> _target(
    BuildContext context,
    ClipTarget target,
    BucketProvider provider,
    ClipStorageCubit cubit,
  ) {
    final l = context.l10n;
    String orNone(String v, String none) => v.isEmpty ? none : v;
    return switch (target) {
      HubTarget() => const [],
      FolderTarget(:final path) => [
        CsGroup(
          children: [
            CsRow(
              key: const Key('storage.path'),
              icon: CsIconsFill.folderOpen,
              title: l.settingsStoragePath,
              value: orNone(path, l.settingsStorageChoose),
              onTap: () => unawaited(
                _edit(
                  context,
                  title: l.settingsStoragePath,
                  initial: path,
                  fieldKey: const Key('storage.pathField'),
                  onSaved: cubit.setFolder,
                ),
              ),
            ),
          ],
        ),
      ],
      final BucketTarget b => [
        Text(l.settingsStorageService, style: context.cs.text.caption),
        const SizedBox(height: CsSpace.s8),
        Wrap(
          spacing: CsSpace.s8,
          runSpacing: CsSpace.s8,
          children: [
            for (final p in BucketProvider.values)
              CsChip(
                key: Key('storage.provider.${p.name}'),
                label: providerLabel(l, p),
                selected: p == provider,
                onTap: () => cubit.setProvider(p),
              ),
          ],
        ),
        if (provider == BucketProvider.other) ...[
          const SizedBox(height: CsSpace.s8),
          Text(
            l.settingsStorageOtherHelper,
            style: context.cs.text.caption.copyWith(
              color: context.cs.colors.inkMuted,
            ),
          ),
        ],
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            for (final (field, icon, title, value, initial) in [
              if (provider == BucketProvider.other)
                (
                  BucketField.endpoint,
                  CsIconsFill.globe,
                  l.settingsStorageEndpoint,
                  orNone(b.endpoint, l.settingsStorageChoose),
                  b.endpoint,
                ),
              if (provider == BucketProvider.r2)
                (
                  BucketField.account,
                  CsIconsFill.identificationCard,
                  l.settingsStorageAccount,
                  orNone(
                    BucketProvider.accountOf(b.endpoint),
                    l.settingsStorageChoose,
                  ),
                  BucketProvider.accountOf(b.endpoint),
                ),
              if (provider != BucketProvider.r2)
                (
                  BucketField.region,
                  CsIconsFill.mapPin,
                  l.settingsStorageRegion,
                  orNone(b.region, l.settingsStorageChoose),
                  b.region,
                ),
              (
                BucketField.bucket,
                CsIconsFill.archive,
                l.settingsStorageBucketName,
                orNone(b.bucket, l.settingsStorageChoose),
                b.bucket,
              ),
              (
                BucketField.prefix,
                CsIconsFill.folderSimple,
                l.settingsStoragePrefix,
                orNone(b.prefix, l.settingsStorageNone),
                b.prefix,
              ),
              (
                BucketField.accessKey,
                CsIconsFill.key,
                l.settingsStorageAccessKey,
                orNone(b.accessKeyId, l.settingsStorageChoose),
                b.accessKeyId,
              ),
            ])
              CsRow(
                key: Key('storage.${field.name}'),
                icon: icon,
                title: title,
                value: value,
                onTap: () => unawaited(
                  _edit(
                    context,
                    title: title,
                    initial: initial,
                    fieldKey: Key('storage.${field.name}Field'),
                    onSaved: (v) => cubit.setBucketField(field, v),
                  ),
                ),
              ),
            CsRow(
              key: const Key('storage.secret'),
              icon: CsIconsFill.lockKey,
              title: l.settingsStorageSecretKey,
              value: b.secretAccessKey != null || b.hasSecret
                  ? l.settingsStorageSecretSaved
                  : l.settingsStorageSecretMissing,
              onTap: () => unawaited(
                _edit(
                  context,
                  title: l.settingsStorageSecretKey,
                  initial: '',
                  obscure: true,
                  fieldKey: const Key('storage.secretField'),
                  onSaved: (v) => cubit.setBucketField(BucketField.secret, v),
                ),
              ),
            ),
          ],
        ),
      ],
    };
  }
}

/// The service's name as its console shows it.
String providerLabel(AppLocalizations l, BucketProvider p) => switch (p) {
  BucketProvider.aws => l.settingsStorageServiceAws,
  BucketProvider.r2 => l.settingsStorageServiceR2,
  BucketProvider.b2 => l.settingsStorageServiceB2,
  BucketProvider.wasabi => l.settingsStorageServiceWasabi,
  BucketProvider.other => l.settingsStorageServiceOther,
};

/// A caption and day chips ("Delete after: 7 · 14 · 30 · 90 · 365 days").
class _Days extends StatelessWidget {
  const _Days({
    required this.label,
    required this.choices,
    required this.selected,
    required this.keyPrefix,
    required this.onSelected,
    this.zeroLabel,
  });

  final String label;
  final List<int> choices;
  final int selected;
  final String keyPrefix;
  final ValueChanged<int> onSelected;
  final String? zeroLabel;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: t.text.caption),
        const SizedBox(height: CsSpace.s8),
        Wrap(
          spacing: CsSpace.s8,
          runSpacing: CsSpace.s8,
          children: [
            for (final d in {...choices, selected}.toList()..sort())
              CsChip(
                key: Key('$keyPrefix.$d'),
                label: d == 0 && zeroLabel != null
                    ? zeroLabel!
                    : l.settingsStorageDays(d),
                selected: d == selected,
                onTap: () => onSelected(d),
              ),
          ],
        ),
      ],
    );
  }
}

/// The hub's disk: free space, clips on it, and whether new clips wait.
class _Disk extends StatelessWidget {
  const _Disk({required this.disk});
  final Storage disk;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        if (disk.diskTotalBytes > 0)
          CsRow(
            key: const Key('storage.disk'),
            icon: CsIconsFill.hardDrive,
            title: l.settingsStorageDisk,
            subtitle: l.settingsStorageDiskOf(formatBytes(disk.diskTotalBytes)),
            value: formatBytes(disk.diskFreeBytes),
            showChevron: false,
          ),
        CsRow(
          key: const Key('storage.clipsSize'),
          icon: CsIconsFill.filmStrip,
          title: l.settingsStorageClipsSize,
          value: formatBytes(disk.clipBytes),
          showChevron: false,
        ),
        if (disk.recordingPaused)
          CsRow(
            key: const Key('storage.paused'),
            icon: CsIconsFill.warningCircle,
            title: l.settingsStoragePaused,
            subtitle: l.settingsStoragePausedHelper,
            destructive: true,
            showChevron: false,
          ),
      ],
    );
  }
}

/// How copying is going, for the saved target.
class _Status extends StatelessWidget {
  const _Status({required this.status});
  final TargetStatus status;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    final last = status.lastCopyAt;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSectionHeader(title: l.settingsStorageCopying),
        CsGroup(
          children: [
            CsRow(
              key: const Key('storage.copied'),
              icon: CsIconsFill.cloudCheck,
              title: l.settingsStorageCopied,
              value: '${status.copied}',
              showChevron: false,
            ),
            CsRow(
              key: const Key('storage.waiting'),
              icon: CsIconsFill.hourglassMedium,
              title: l.settingsStorageWaiting,
              value: '${status.pending}',
              showChevron: false,
            ),
            CsRow(
              key: const Key('storage.lastCopy'),
              icon: CsIconsFill.clockCounterClockwise,
              title: l.settingsStorageLastCopy,
              value: last == null
                  ? l.settingsStorageNotYet
                  : timeAgo(l, last, now, locale),
              showChevron: false,
            ),
            if (status.lastError case final error?)
              CsRow(
                key: const Key('storage.error'),
                icon: CsIconsFill.warningCircle,
                title: l.settingsStorageProblem,
                subtitle: error,
                showChevron: false,
              ),
          ],
        ),
        if (status.lastError != null)
          Padding(
            padding: const EdgeInsets.only(top: CsSpace.s8),
            child: Text(
              l.settingsStorageRetrying,
              style: t.text.caption.copyWith(color: t.colors.inkMuted),
            ),
          ),
      ],
    );
  }
}
