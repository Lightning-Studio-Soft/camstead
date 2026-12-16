import 'dart:async';

import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/gallery/save_outcome_toast.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/export_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// History → Day → Export: a span of the 24/7 run under the playhead
/// (2026-10-17). The sheet's cubit deletes the hub's copy when it closes.
Future<void> showExportSheet(
  BuildContext context, {
  required HubRepository hub,
  required String cameraId,
  required TimelineContinuous run,
  required DateTime at,
}) {
  final now = GetIt.I<AppClock>().now();
  final latest = run.end.isAfter(now) ? now : run.end;
  final (from, to) = ExportCubit.initialSpan(at, run.start, latest);
  return showCsSheet<void>(
    context,
    title: context.l10n.clipExportTitle,
    scrollable: true,
    builder: (_) => BlocProvider(
      create: (_) => ExportCubit(
        hub,
        cameraId: cameraId,
        from: from,
        to: to,
        earliest: run.start,
        latest: latest,
        sharer: GetIt.I<Sharer>(),
        gallery: GetIt.I<GallerySaver>(),
      ),
      child: const ExportSheet(),
    ),
  );
}

/// Pick a start and an end (up to an hour), then Export; the hub joins
/// the minutes, the file comes here, and Download or Share.
class ExportSheet extends StatelessWidget {
  const ExportSheet({super.key});

  static String failureLabel(AppLocalizations l, AppFailure? f) =>
      switch (f?.code) {
        'no_video' => l.clipExportNoVideo,
        'disk_full' =>
          !phoneOnlyActive()
              ? l.clipExportDiskFull
              : onThisComputer()
              ? l.desktopErrorDiskFull
              : l.errorDiskFullPhone,
        'busy' => l.clipExportBusy,
        'invalid_request' => l.clipExportTooLong,
        _ => failureText(l, f),
      };

  Future<void> _pick(
    BuildContext context,
    DateTime current,
    void Function(DateTime) apply,
  ) async {
    final local = current.toLocal();
    final picked = await showTimePicker(
      context: context,
      initialTime: TimeOfDay.fromDateTime(local),
    );
    if (picked == null || !context.mounted) return;
    apply(
      DateTime(
        local.year,
        local.month,
        local.day,
        picked.hour,
        picked.minute,
      ).toUtc(),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final locale = Localizations.localeOf(context).toString();
    final cubit = context.read<ExportCubit>();
    final muted = t.text.caption.copyWith(color: t.colors.inkMuted);
    return BlocBuilder<ExportCubit, ExportSheetState>(
      builder: (context, s) {
        final picking = s.phase == ExportPhase.pick;
        final children = <Widget>[
          CsGroup(
            children: [
              CsRow(
                key: const Key('export.from'),
                icon: CsIconsFill.clockClockwise,
                title: l.clipExportFrom,
                value: clockTime(s.from, locale),
                onTap: picking
                    ? () => unawaited(_pick(context, s.from, cubit.setFrom))
                    : null,
              ),
              CsRow(
                key: const Key('export.to'),
                icon: CsIconsFill.clockCountdown,
                title: l.clipExportTo,
                value: clockTime(s.to, locale),
                onTap: picking
                    ? () => unawaited(_pick(context, s.to, cubit.setTo))
                    : null,
              ),
              CsRow(
                key: const Key('export.length'),
                icon: CsIconsFill.timer,
                title: l.clipExportLength,
                value: durationLabel(l, s.length),
                showChevron: false,
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s8),
          Text(l.clipExportCap, key: const Key('export.cap'), style: muted),
          const SizedBox(height: CsSpace.s20),
          ..._phase(context, s, cubit, muted),
        ];
        return Column(
          key: const Key('export.sheet'),
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: children,
        );
      },
    );
  }

  List<Widget> _phase(
    BuildContext context,
    ExportSheetState s,
    ExportCubit cubit,
    TextStyle muted,
  ) {
    final l = context.l10n;
    final t = context.cs;
    switch (s.phase) {
      case ExportPhase.pick:
        return [
          CsButton(
            key: const Key('export.start'),
            label: l.clipExportAction,
            icon: CsIconsBold.export,
            onPressed: s.valid ? () => unawaited(cubit.start()) : null,
          ),
        ];
      case ExportPhase.preparing || ExportPhase.downloading:
        final preparing = s.phase == ExportPhase.preparing;
        return [
          ClipRRect(
            borderRadius: BorderRadius.circular(t.radii.button),
            child: LinearProgressIndicator(
              key: const Key('export.progress'),
              value: preparing ? null : (s.progress ?? 0),
              minHeight: CsSpace.s8,
              color: t.colors.primary,
              backgroundColor: t.colors.surface,
            ),
          ),
          const SizedBox(height: CsSpace.s8),
          Text(
            preparing ? l.clipExportPreparing : l.clipExportDownloading,
            key: const Key('export.status'),
            style: muted,
            textAlign: TextAlign.center,
          ),
        ];
      case ExportPhase.ready:
        final e = s.export;
        return [
          CsCard(
            key: const Key('export.ready'),
            child: Row(
              children: [
                Icon(
                  CsIconsFill.checkCircle,
                  color: t.colors.success,
                  size: 28,
                ),
                const SizedBox(width: CsSpace.s12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(l.clipExportReady, style: t.text.headline),
                      if (e != null)
                        Text(
                          joinDot([
                            durationLabel(
                              l,
                              Duration(milliseconds: e.durationMs),
                            ),
                            formatBytes(e.sizeBytes),
                            if (e.audio) l.clipExportWithSound,
                          ]),
                          style: muted,
                        ),
                      if (e != null && e.skippedMs >= 1000)
                        Text(
                          l.clipExportSkipped(
                            durationLabel(
                              l,
                              Duration(milliseconds: e.skippedMs),
                            ),
                          ),
                          key: const Key('export.skipped'),
                          style: muted,
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: CsSpace.s16),
          _ReadyActions(cubit: cubit),
        ];
      case ExportPhase.failed:
        return [
          Text(
            failureLabel(l, s.failure),
            key: const Key('export.failed'),
            style: t.text.body.copyWith(color: t.colors.danger),
            textAlign: TextAlign.center,
          ),
          const SizedBox(height: CsSpace.s12),
          CsButton.secondary(
            key: const Key('export.again'),
            label: l.commonRetry,
            icon: CsIconsBold.arrowClockwise,
            onPressed: cubit.again,
          ),
        ];
    }
  }
}

/// Download and Share once the file is here; stacked at large text.
class _ReadyActions extends StatefulWidget {
  const _ReadyActions({required this.cubit});
  final ExportCubit cubit;

  @override
  State<_ReadyActions> createState() => _ReadyActionsState();
}

class _ReadyActionsState extends State<_ReadyActions> {
  var _saving = false;

  Future<void> _save() async {
    setState(() => _saving = true);
    final outcome = await widget.cubit.saveToGallery();
    if (!mounted) return;
    setState(() => _saving = false);
    if (outcome != null) showSaveOutcome(context, outcome);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final save = CsButton.secondary(
      key: const Key('export.download'),
      label: l.mediaSaveDownload,
      icon: CsIconsBold.downloadSimple,
      loading: _saving,
      onPressed: _saving ? null : () => unawaited(_save()),
    );
    final share = CsButton(
      key: const Key('export.share'),
      label: l.mediaSaveShare,
      icon: CsIconsBold.shareNetwork,
      onPressed: () => unawaited(widget.cubit.share()),
    );
    // A computer saves with Save as and shares nothing (ADR 0109).
    if (!PlatformCaps.current.shareSheet) return save;
    final large = MediaQuery.textScalerOf(context).scale(16) > 24;
    if (large) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          save,
          const SizedBox(height: CsSpace.s12),
          share,
        ],
      );
    }
    return Row(
      children: [
        Expanded(child: save),
        const SizedBox(width: CsSpace.s12),
        Expanded(child: share),
      ],
    );
  }
}
