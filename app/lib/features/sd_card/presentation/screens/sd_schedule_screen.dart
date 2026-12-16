import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/email/presentation/widgets/delivery_widgets.dart';
import 'package:camstead/features/sd_card/presentation/cubit/sd_schedule_cubit.dart';
import 'package:camstead/features/sd_card/sd_card_routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// The card's week on its own page (the SD card page shows it too).
class SdScheduleScreen extends StatelessWidget {
  const SdScheduleScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.sdCardSchedule)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey('sdSchedule.$cameraId'),
        create: (_) {
          final cubit = SdScheduleCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const SdScheduleView(),
      );
    },
  );
}

/// What a save ended with, as a toast (an [SdScheduleCubit]'s effects).
void showSdScheduleFeedback(BuildContext context, SdScheduleState s) {
  final l = context.l10n;
  switch (s.effect) {
    case SdScheduleEffect.saved:
      CsToast.show(context, l.sdCardSaved, kind: CsToastKind.success);
    case SdScheduleEffect.changed:
      CsToast.show(context, l.emailChanged, kind: CsToastKind.warning);
    case SdScheduleEffect.failed:
      showFailure(context, s.failure);
    case null:
      break;
  }
}

/// When the camera records to its card: one week per trigger (a detection,
/// or around the clock), hour by hour. Changes wait for Save.
class SdScheduleView extends StatelessWidget {
  const SdScheduleView({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocConsumer<SdScheduleCubit, SdScheduleState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: showSdScheduleFeedback,
      builder: (context, s) {
        final cubit = context.read<SdScheduleCubit>();
        return UnsavedGuard(
          dirty: s.dirty,
          onDiscard: cubit.discard,
          child: Scaffold(
            appBar: CsAppBar(
              title: Text(l.sdCardSchedule),
              actions: [
                IconButton(
                  key: const Key('sdSchedule.reload'),
                  tooltip: l.commonRetry,
                  icon: const Icon(CsIcons.arrowClockwise),
                  onPressed: s.busy || s.dirty
                      ? null
                      : () => unawaited(cubit.load()),
                ),
              ],
            ),
            body: ListView(
              key: const Key('sdSchedule.list'),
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
                if (s.schedule == null && s.loading)
                  CsSkeleton(height: 260, radius: t.radii.cardBr)
                else if (s.unsupported)
                  CsEmptyState(
                    key: const Key('sdSchedule.unsupported'),
                    icon: CsIconsFill.simCard,
                    title: l.sdCardUnsupported,
                  )
                else if (s.schedule == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else
                  SdScheduleWeeks(state: s),
              ],
            ),
          ),
        );
      },
    );
  }
}

/// The card's weeks as rows that open the week editor, what they mean,
/// and Save ([alwaysSave]: shown before there's anything to save).
class SdScheduleWeeks extends StatelessWidget {
  const SdScheduleWeeks({
    required this.state,
    this.title,
    this.alwaysSave = true,
    super.key,
  });

  final SdScheduleState state;

  /// The header over the weeks (else "Records on the card").
  final String? title;
  final bool alwaysSave;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = state;
    final cubit = context.read<SdScheduleCubit>();
    final edit = cubit.canEdit && !s.busy;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSectionHeader(title: title ?? l.sdCardRecordsWhen),
        WeekRows(
          key: const Key('sdSchedule.weeks'),
          weeks: s.weeks,
          keyPrefix: 'sdSchedule',
          editable: edit,
          pathOf: (trigger) => SdCardPaths.week(cubit.cameraId, trigger),
          onChanged: cubit.setWeek,
        ),
        CsFootnote(l.sdCardScheduleNote),
        if (s.schedule!.streams.length > 1)
          CsFootnote(l.sdCardBothStreams, key: const Key('sdSchedule.streams')),
        if (alwaysSave || s.dirty || s.saving) ...[
          const SizedBox(height: CsSpace.s24),
          CsButton(
            key: const Key('sdSchedule.save'),
            label: l.commonSave,
            loading: s.saving,
            onPressed: s.dirty && edit ? () => unawaited(cubit.save()) : null,
          ),
        ],
      ],
    );
  }
}
