import 'dart:async';

import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/card/presentation/cubit/card_cubit.dart';
import 'package:camstead/features/card/presentation/widgets/format_sheets.dart';
import 'package:camstead/features/email/presentation/widgets/delivery_widgets.dart';
import 'package:camstead/features/sd_card/presentation/cubit/sd_schedule_cubit.dart';
import 'package:camstead/features/sd_card/presentation/screens/sd_schedule_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_controls_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:collection/collection.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// "179.2" for MiB in GiB, one decimal.
String gib(int mib) => (mib / 1024).toStringAsFixed(1);

String cardStateLabel(AppLocalizations l, CardState s) => switch (s) {
  CardState.ready => l.cardStateReady,
  CardState.unformatted => l.cardStateUnformatted,
  CardState.unmounted => l.cardStateUnmounted,
  CardState.none => l.cardStateNone,
};

/// "HD and Standard", "HD", "Standard".
String cardStreamsLabel(AppLocalizations l, List<StreamKind> streams) =>
    switch ((
      streams.contains(StreamKind.main),
      streams.contains(StreamKind.sub),
    )) {
      (true, true) => l.cardStreamsBoth,
      (true, false) => l.cardStreamsMain,
      _ => l.cardStreamsSub,
    };

/// The card can record: its recording settings and week apply.
bool cardReady(CardViewState s) => s.card?.state == CardState.ready;

/// Whether the recording settings and the week are shown: the card can
/// record, or the camera has no card page of its own but a week to its
/// card (it records to one).
bool cardRecords(CardViewState c, SdScheduleState w) =>
    cardReady(c) || (c.unsupported && w.schedule != null);

/// Reads the page a part at a time, the card first: the E1 Pro's HTTPS is
/// slow, and a card that can't record has no recording settings to show.
/// A camera without a card page of its own: its week first, which only a
/// camera recording to a card has.
Future<void> loadCardPage(
  CardCubit card,
  CameraControlsCubit recording,
  SdScheduleCubit schedule,
) async {
  await card.load();
  if (card.isClosed) return;
  if (cardReady(card.state)) {
    await loadCardRecording(recording, schedule);
  } else if (card.state.unsupported) {
    await schedule.load();
    if (recording.isClosed || schedule.state.schedule == null) return;
    await recording.load();
  }
}

/// The camera's recording settings, then the card's week.
Future<void> loadCardRecording(
  CameraControlsCubit recording,
  SdScheduleCubit schedule,
) async {
  if (recording.isClosed) return;
  await recording.load();
  if (schedule.isClosed) return;
  await schedule.load();
}

/// Camera settings → SD card: the camera's own card on one page. Its state
/// and space; what the camera records to it (on or off, around the clock,
/// before and after events); its week, hour by hour; what it does when
/// full; and a format that asks twice (the owner's). The camera's
/// recording section, the card's week and the card itself each keep
/// their own cubit.
class CardScreen extends StatelessWidget {
  const CardScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.cardTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return CardPage(key: ValueKey(cameraId), hub: hub, cameraId: cameraId);
    },
  );
}

/// The three cubits of the page, loaded in turn and closed with it.
class CardPage extends StatefulWidget {
  const CardPage({required this.hub, required this.cameraId, super.key});
  final HubRepository hub;
  final String cameraId;

  @override
  State<CardPage> createState() => _CardPageState();
}

class _CardPageState extends State<CardPage> {
  late final card = CardCubit(widget.hub, widget.cameraId);
  late final recording = CameraControlsCubit(
    widget.hub,
    widget.cameraId,
    'recording',
  );
  late final schedule = SdScheduleCubit(widget.hub, widget.cameraId);

  @override
  void initState() {
    super.initState();
    // The listeners are built before any answer comes back.
    unawaited(loadCardPage(card, recording, schedule));
  }

  @override
  void dispose() {
    unawaited(card.close());
    unawaited(recording.close());
    unawaited(schedule.close());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MultiBlocProvider(
    providers: [
      BlocProvider.value(value: card),
      BlocProvider.value(value: recording),
      BlocProvider.value(value: schedule),
    ],
    child: const CardView(),
  );
}

/// `recordAlways` as a field's value: around the clock on or off.
Object? _always(CameraControlsState s) =>
    s.settings?.fields.where((f) => f.id == 'recordAlways').firstOrNull?.value;

class CardView extends StatelessWidget {
  const CardView({super.key});

  @override
  Widget build(BuildContext context) {
    final cardCubit = context.read<CardCubit>();
    final recording = context.read<CameraControlsCubit>();
    final schedule = context.read<SdScheduleCubit>();
    return MultiBlocListener(
      listeners: [
        BlocListener<CardCubit, CardViewState>(
          listenWhen: (a, b) => a.effectId != b.effectId,
          listener: (context, s) {
            final l = context.l10n;
            switch (s.effect) {
              case CardEffect.saved:
                CsToast.show(context, l.cardSaved, kind: CsToastKind.success);
              case CardEffect.formatted:
                CsToast.show(
                  context,
                  l.cardFormatted,
                  kind: CsToastKind.success,
                );
                // A card that can record now: its settings and week.
                if (cardReady(s)) {
                  unawaited(loadCardRecording(recording, schedule));
                }
              case CardEffect.changed:
                CsToast.show(context, l.cardChanged, kind: CsToastKind.warning);
              case CardEffect.formatUnanswered:
                CsToast.show(
                  context,
                  l.cardFormatOffline,
                  kind: CsToastKind.warning,
                );
              case CardEffect.failed:
                showFailure(context, s.failure);
              case null:
                break;
            }
          },
        ),
        BlocListener<CameraControlsCubit, CameraControlsState>(
          listenWhen: (a, b) => a.effectId != b.effectId,
          listener: showCameraControlsFeedback,
        ),
        // Around the clock is the week's too: read it again.
        BlocListener<CameraControlsCubit, CameraControlsState>(
          listenWhen: (a, b) =>
              a.effectId != b.effectId && _always(a) != _always(b),
          listener: (_, _) => unawaited(schedule.load()),
        ),
        BlocListener<SdScheduleCubit, SdScheduleState>(
          listenWhen: (a, b) => a.effectId != b.effectId,
          listener: (context, s) {
            showSdScheduleFeedback(context, s);
            // The week holds around the clock: the switch reads it again.
            if (s.effect == SdScheduleEffect.saved) {
              unawaited(recording.load());
            }
          },
        ),
      ],
      child: Builder(
        builder: (context) {
          final l = context.l10n;
          final c = context.watch<CardCubit>().state;
          final r = context.watch<CameraControlsCubit>().state;
          final w = context.watch<SdScheduleCubit>().state;
          // Nothing reloads while a part is out or the week has edits
          // (the parts of a card that can't record are never read).
          final busy =
              c.busy ||
              c.loading ||
              w.dirty ||
              w.saving ||
              r.saving ||
              ((cardReady(c) || c.unsupported) && w.loading) ||
              (cardRecords(c, w) && r.loading);
          return UnsavedGuard(
            dirty: w.dirty,
            onDiscard: schedule.discard,
            child: Scaffold(
              appBar: CsAppBar(
                title: Text(l.cardTitle),
                actions: [
                  IconButton(
                    key: const Key('card.reload'),
                    tooltip: l.commonRetry,
                    icon: const Icon(CsIcons.arrowClockwise),
                    onPressed: busy
                        ? null
                        : () => unawaited(
                            loadCardPage(cardCubit, recording, schedule),
                          ),
                  ),
                ],
              ),
              body: ListView(
                key: const Key('card.list'),
                padding: CsLayout.inset(
                  context,
                  const EdgeInsets.fromLTRB(
                    CsSpace.screen,
                    CsSpace.s8,
                    CsSpace.screen,
                    CsSpace.s40,
                  ),
                ),
                children: _children(context, c, r, w),
              ),
            ),
          );
        },
      ),
    );
  }

  List<Widget> _children(
    BuildContext context,
    CardViewState c,
    CameraControlsState r,
    SdScheduleState w,
  ) {
    final l = context.l10n;
    final t = context.cs;
    final cubit = context.read<CardCubit>();
    final view = c.view;
    void retry() => unawaited(
      loadCardPage(
        cubit,
        context.read<CameraControlsCubit>(),
        context.read<SdScheduleCubit>(),
      ),
    );
    // No card page of its own: its week says whether it records to a card.
    final noPage = view == null && c.unsupported;
    if (view == null && (c.loading || noPage && w.loading)) {
      return [CsSkeleton(height: 240, radius: t.radii.cardBr)];
    }
    if (noPage && w.unsupported) {
      return [
        CsEmptyState(
          key: const Key('card.unsupported'),
          icon: CsIcons.simCard,
          title: l.cardUnsupported,
        ),
      ];
    }
    if (view == null && (!noPage || w.schedule == null)) {
      return [
        CsEmptyState(
          key: const Key('card.failed'),
          icon: CsIcons.wifiSlash,
          title: failureText(l, noPage ? w.failure : c.failure),
          actionLabel: l.commonRetry,
          onAction: retry,
        ),
      ];
    }
    final records = cardRecords(c, w);
    final recordGone =
        _unsupported(r.failure) || r.settings?.fields.isEmpty == true;
    final weekGone = w.unsupported;
    final has = view != null && view.state != CardState.none;
    // A new card records nothing until it's formatted: that comes first.
    final first = view?.state == CardState.unformatted;
    final missing = records ? [recordGone, weekGone].where((g) => g).length : 0;
    final parts = <Widget>[
      if (view != null) _CardStatus(card: view),
      if (has && first) ...[
        const SizedBox(height: CsSpace.s16),
        ..._format(context, c),
      ],
      if (records && !recordGone)
        _RecordingPart(state: r, overwriteOnCard: view?.overwrite != null),
      if (records && !weekGone) _WeekPart(state: w),
      if (has) ..._storage(context, c, view),
      if (has && !first) ...[
        const SizedBox(height: CsSpace.s32),
        ..._format(context, c),
      ],
      if (missing > 0)
        CsFootnote(l.camerasSomeMissing, key: const Key('card.missing')),
    ];
    return [for (final (i, w) in parts.indexed) CsEntrance(index: i, child: w)];
  }

  static bool _unsupported(AppFailure? f) => f?.kind == FailureKind.unsupported;

  /// What it does when full, and what it records.
  List<Widget> _storage(
    BuildContext context,
    CardViewState s,
    CameraCard card,
  ) {
    final l = context.l10n;
    final cubit = context.read<CardCubit>();
    final editable = cubit.canEdit && !s.busy;
    final overwrite = card.overwrite;
    if (overwrite == null && card.streams.isEmpty) return const [];
    return [
      CsSectionHeader(title: l.cardPageStorage),
      CsGroup(
        children: [
          if (overwrite != null)
            CsSwitchRow(
              key: const Key('card.overwrite'),
              icon: CsIcons.arrowsClockwise,
              title: l.cardOverwrite,
              subtitle: overwrite ? l.cardOverwriteOn : l.cardOverwriteOff,
              value: overwrite,
              onChanged: editable
                  ? (on) => unawaited(cubit.setOverwrite(on: on))
                  : null,
            ),
          if (card.streams.isNotEmpty)
            CsRow(
              key: const Key('card.streams'),
              icon: CsIcons.filmStrip,
              title: l.cardStreams,
              value: cardStreamsLabel(l, card.streams),
              showChevron: false,
            ),
        ],
      ),
    ];
  }

  /// Format, last (first for a new card), behind its two steps.
  List<Widget> _format(BuildContext context, CardViewState s) {
    final l = context.l10n;
    final cubit = context.read<CardCubit>();
    final first = s.view?.state == CardState.unformatted;
    if (s.formatting) return const [_Formatting()];
    if (!cubit.canFormat) {
      return [
        CsFootnote(l.cardFormatOwnerOnly, key: const Key('card.ownerFormats')),
      ];
    }
    return [
      CsButton(
        key: const Key('card.format'),
        label: l.cardFormat,
        icon: CsIcons.eraser,
        variant: first ? CsButtonVariant.primary : CsButtonVariant.destructive,
        onPressed: s.busy ? null : () => unawaited(_formatFlow(context)),
      ),
      CsFootnote(l.cardFormatHint),
    ];
  }

  Future<void> _formatFlow(BuildContext context) async {
    final cubit = context.read<CardCubit>();
    if (await confirmFormat(context)) await cubit.format();
  }
}

/// The camera's own recording settings (its `recording` section): on or
/// off, around the clock, before and after events. When full is the
/// card's ([overwriteOnCard]), shown under Storage instead.
class _RecordingPart extends StatelessWidget {
  const _RecordingPart({required this.state, required this.overwriteOnCard});
  final CameraControlsState state;
  final bool overwriteOnCard;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final s = state;
    // On or off and around the clock first, then before and after events;
    // anything else the camera adds after them, as it lists them.
    int order(CameraSetting f) => switch (f.id) {
      'recordingEnabled' => 0,
      'recordAlways' => 1,
      'preRecording' => 2,
      'postRecording' => 3,
      _ => 4,
    };
    final fields = <CameraSetting>[
      for (final f in s.settings?.fields ?? const <CameraSetting>[])
        if (!(overwriteOnCard && f.id == 'overwrite')) f,
    ];
    mergeSort(fields, compare: (a, b) => order(a).compareTo(order(b)));
    return Column(
      key: const Key('card.recording'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSectionHeader(title: l.cardPageRecording),
        if (s.settings == null && s.loading)
          CsSkeleton(height: 180, radius: t.radii.cardBr)
        else if (s.settings == null)
          _PartFailed(
            key: const Key('card.recording.failed'),
            failure: s.failure,
            onRetry: () =>
                unawaited(context.read<CameraControlsCubit>().load()),
          )
        else
          CsGroup(
            children: [
              for (final f in fields)
                CameraSettingTile(
                  field: f,
                  saving: s.saving || s.loading,
                  icon: switch (f.id) {
                    'recordingEnabled' => CsIcons.record,
                    'recordAlways' => CsIcons.clock,
                    'preRecording' => CsIcons.rewind,
                    'postRecording' => CsIcons.fastForward,
                    'overwrite' => CsIcons.arrowsClockwise,
                    _ => CsIcons.gear,
                  },
                ),
            ],
          ),
      ],
    );
  }
}

/// The card's week, hour by hour, per trigger; Save once something
/// changed.
class _WeekPart extends StatelessWidget {
  const _WeekPart({required this.state});
  final SdScheduleState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final s = state;
    if (s.schedule == null) {
      return Column(
        key: const Key('card.week'),
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          CsSectionHeader(title: l.cardPageWeek),
          if (s.loading)
            CsSkeleton(height: 240, radius: t.radii.cardBr)
          else
            _PartFailed(
              key: const Key('card.week.failed'),
              failure: s.failure,
              onRetry: () => unawaited(context.read<SdScheduleCubit>().load()),
            ),
        ],
      );
    }
    return SdScheduleWeeks(
      key: const Key('card.week'),
      state: s,
      title: l.cardPageWeek,
      alwaysSave: false,
    );
  }
}

/// A part that didn't load: why, and Retry (never "not on this camera").
class _PartFailed extends StatelessWidget {
  const _PartFailed({required this.failure, required this.onRetry, super.key});
  final AppFailure? failure;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(CsIcons.wifiSlash, size: 20, color: t.colors.inkMuted),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Text(failureText(l, failure), style: t.text.body),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s8),
          CsButton.ghost(
            label: l.commonRetry,
            icon: CsIcons.arrowClockwise,
            onPressed: onRetry,
          ),
        ],
      ),
    );
  }
}

/// The card's state, and its space as a bar.
class _CardStatus extends StatelessWidget {
  const _CardStatus({required this.card});
  final CameraCard card;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final (icon, tint, hint) = switch (card.state) {
      CardState.ready => (CsIconsFill.simCard, c.primary, l.cardReadyHint),
      CardState.unformatted => (
        CsIconsFill.warning,
        c.warning,
        l.cardUnformattedHint,
      ),
      CardState.unmounted => (
        CsIconsFill.warningCircle,
        c.danger,
        l.cardUnmountedHint,
      ),
      CardState.none => (CsIcons.simCard, c.inkMuted, l.cardNoneHint),
    };
    final share = card.usedShare;
    final capacity = card.capacityMib;
    final used = card.usedMib;
    final free = card.freeMib;
    return CsCard(
      key: const Key('card.status'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(icon, color: tint, size: 24),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      cardStateLabel(l, card.state),
                      key: const Key('card.state'),
                      style: t.text.headline,
                    ),
                    Text(hint, style: t.text.caption),
                  ],
                ),
              ),
            ],
          ),
          // A card that doesn't record has no space to speak of: its size.
          if (card.state != CardState.ready && capacity != null) ...[
            const SizedBox(height: CsSpace.s12),
            Text(
              l.cardSize(gib(capacity)),
              key: const Key('card.size'),
              style: t.text.body,
            ),
          ] else if (capacity != null && used != null && share != null) ...[
            const SizedBox(height: CsSpace.s16),
            ClipRRect(
              borderRadius: t.radii.pillBr,
              child: LinearProgressIndicator(
                key: const Key('card.space'),
                value: share,
                minHeight: 8,
              ),
            ),
            const SizedBox(height: CsSpace.s8),
            Text(l.cardUsed(gib(used), gib(capacity)), style: t.text.body),
            if (free != null)
              Text(l.cardFree(gib(free)), style: t.text.caption),
          ],
        ],
      ),
    );
  }
}

/// In place of Format while the camera formats.
class _Formatting extends StatelessWidget {
  const _Formatting();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('card.formatting'),
      child: Row(
        children: [
          const SizedBox.square(
            dimension: 22,
            child: CircularProgressIndicator(strokeWidth: 2.5),
          ),
          const SizedBox(width: CsSpace.s16),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(l.cardFormatting, style: t.text.label),
                Text(l.cardFormattingHint, style: t.text.caption),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
