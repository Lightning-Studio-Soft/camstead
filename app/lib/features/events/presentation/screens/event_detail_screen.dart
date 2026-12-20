import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/widgets/event_picture.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:camstead/features/events/presentation/widgets/clip_player.dart';
import 'package:camstead/features/history/presentation/cubit/history_pick.dart';
import 'package:camstead/features/live/presentation/live_layout.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

class EventDetailScreen extends StatelessWidget {
  const EventDetailScreen({required this.args, super.key});
  final EventRouteArgs args;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final view = BlocProvider(
        create: (_) {
          final cubit = GetIt.I<EventDetailCubit>(param1: hub, param2: args);
          unawaited(cubit.start());
          return cubit;
        },
        child: EventDetailView(hub: hub, heroScope: args.heroScope),
      );
      // Cloud AI's caption, as in History (ADR 0116). Beside History's
      // list its cubit is already there.
      if (!GetIt.I.isRegistered<CloudAiCubit>() ||
          context.findAncestorWidgetOfExactType<BlocProvider<CloudAiCubit>>() !=
              null) {
        return view;
      }
      return BlocProvider<CloudAiCubit>(
        create: (_) {
          final ai = GetIt.I<CloudAiCubit>(param1: hub);
          unawaited(ai.load());
          return ai;
        },
        child: view,
      );
    },
  );
}

/// One event: the picture from when it started, its clip with History's
/// controls (and Open clip for History's player), what and where, and a
/// way to the camera's live view.
class EventDetailView extends StatelessWidget {
  const EventDetailView({
    required this.hub,
    required this.heroScope,
    this.autoplay = true,
    super.key,
  });
  final HubRepository hub;
  final String heroScope;

  /// Play the clip once it's fetched (goldens: off).
  final bool autoplay;

  Future<void> _delete(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<EventDetailCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.eventsDeleteTitle,
      confirmLabel: l.commonRemove,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('event.confirmDelete'),
    );
    if (ok) await cubit.delete();
  }

  /// The camera: its name from the alert until the hub says it, a spinner
  /// for what it hasn't said yet, and, when it can't be reached, that.
  Widget _cameraRow(BuildContext context, EventDetailState s) {
    final l = context.l10n;
    final camera = s.camera;
    final name = camera?.name ?? s.alertCameraName;
    final offline = camera == null && s.unreached
        ? failureText(l, const AppFailure(FailureKind.offline))
        : null;
    return CsRow(
      key: const Key('event.camera'),
      icon: CsIconsFill.videoCamera,
      title: name.isEmpty ? (offline ?? '') : name,
      subtitle: name.isEmpty ? null : offline,
      value: camera?.model,
      trailing: camera == null && s.cameraPending
          ? CsSpinner(
              key: const Key('event.cameraSpinner'),
              label: l.commonLoading,
            )
          : null,
    );
  }

  /// The event's clip in History's player, with its tools and their role
  /// rules (2026-12-10). Beside History's list it takes the
  /// event's place there; else it opens on top, and coming back shows the
  /// clip as it is then.
  Future<void> _openClip(
    BuildContext context,
    HubClip clip,
    String? cameraName,
  ) async {
    final args = ClipRouteArgs(clip: clip, cameraName: cameraName);
    final pick = CsPane.maybeOf(context) == null
        ? null
        : context.read<HistoryPick?>();
    if (pick != null) {
      pick.select(args);
      return;
    }
    final cubit = context.read<EventDetailCubit>();
    await context.push<Object?>(AppRoutes.clip(clip.id), extra: args);
    if (!cubit.isClosed) await cubit.refreshClip();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final owner = context.read<EventDetailCubit>().role.manages;
    return BlocConsumer<EventDetailCubit, EventDetailState>(
      listenWhen: (a, b) => a.deleted != b.deleted || a.failure != b.failure,
      listener: (context, s) {
        if (s.deleted) {
          closePage(context, true);
        } else if (s.failure != null) {
          showFailure(context, s.failure);
        }
      },
      builder: (context, s) {
        final e = s.event;
        final when = e.startedAt.toLocal();
        final player = EventClipPlayer(
          picture: Hero(
            tag: eventHeroTag(e.id, heroScope),
            child: EventPicture(
              hub: hub,
              event: e,
              initial: s.picture,
              waiting: s.loading,
              preview: s.previewShown,
            ),
          ),
          hasClip: e.hasClip,
          autoplay: autoplay,
          loading: s.clipStatus == ClipStatus.loading,
          source: s.clipStatus == ClipStatus.ready ? s.clip : null,
          onPlay: () => unawaited(context.read<EventDetailCubit>().playClip()),
          onExpand: s.clipInfo == null
              ? null
              : () =>
                    unawaited(_openClip(context, s.clipInfo!, s.camera?.name)),
        );
        final details = <Widget>[
          CsGroup(
            children: [
              CsRow(
                icon: detectionIcon(e.kind),
                title: eventLabel(l, e),
                value: durationLabel(l, e.duration),
              ),
              // What happened, in a line: Cloud AI's, else the hub's
              // own (ADR 0113, 0116; contracts/ai.md).
              if (pickCaption(
                    cloud: context.select<CloudAiCubit?, EventCaption?>(
                      (c) => c?.state.captions[e.id],
                    ),
                    hub: switch (e.ai?.caption) {
                      final text? => EventCaption(
                        text: text,
                        source: CaptionSource.hub,
                      ),
                      null => null,
                    },
                  )
                  case final caption?)
                CsRow(
                  key: const Key('event.caption'),
                  icon: CsIconsFill.sparkle,
                  title: caption,
                ),
              _cameraRow(context, s),
              CsRow(
                icon: CsIconsFill.clock,
                title: DateFormat.MMMEd(locale).format(when),
                value: DateFormat.jms(locale).format(when),
              ),
              if (s.clipInfo != null)
                CsSwitchRow(
                  key: const Key('event.keep'),
                  icon: CsIconsFill.bookmarkSimple,
                  title: l.eventsKeepClip,
                  subtitle: s.clipInfo!.kept || s.clipInfo!.expiresAt == null
                      ? l.eventsKeptForever
                      : l.eventsExpires(
                          DateFormat.MMMd(locale)
                              .format(s.clipInfo!.expiresAt!.toLocal()),
                        ),
                  value: s.clipInfo!.kept,
                  onChanged: s.keeping
                      ? null
                      : (v) => unawaited(
                          context.read<EventDetailCubit>().setKept(kept: v),
                        ),
                ),
              // Too many of these, or not enough: this camera's ticks.
              CsRow(
                key: const Key('event.alerts'),
                icon: CsIconsFill.bell,
                title: l.alertsOpen,
                onTap: () =>
                    unawaited(context.push(AlertsPaths.camera(e.cameraId))),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s24),
          CsButton(
            key: const Key('event.watch'),
            label: l.eventsWatchLive,
            icon: CsIconsFill.play,
            onPressed: () =>
                unawaited(context.push(AppRoutes.camera(e.cameraId))),
          ),
          if (owner) ...[
            const SizedBox(height: CsSpace.s8),
            CsButton(
              key: const Key('event.delete'),
              label: l.eventsDelete,
              variant: CsButtonVariant.destructive,
              icon: CsIcons.trash,
              loading: s.deleting,
              onPressed: () => unawaited(_delete(context)),
            ),
          ],
        ];
        return Scaffold(
          appBar: CsAppBar(
            // Beside History's list: close it, not back.
            leading: CsPane.maybeOf(context) == null
                ? null
                : IconButton(
                    key: const Key('event.close'),
                    tooltip: l.commonClose,
                    icon: const Icon(CsIcons.x),
                    onPressed: () => closePage(context),
                  ),
            // "Someone at Front Door" (2026-12-04).
            title: Text(
              eventSentence(
                l,
                e,
                s.camera?.name ??
                    (s.alertCameraName.isEmpty ? null : s.alertCameraName),
              ),
              key: const Key('event.title'),
            ),
          ),
          body: _body(context, player, details),
        );
      },
    );
  }

  /// The picture over the details; on a phone on its side (ADR 0122) beside
  /// them, so both are on the screen.
  Widget _body(BuildContext context, Widget player, List<Widget> details) {
    final area = MediaQuery.sizeOf(context);
    final safe = MediaQuery.paddingOf(context);
    final column = CsLayout.windowSize(context).height < CsLayout.compactHeight
        ? LiveLayout.shortColumn(area.width - safe.horizontal)
        : null;
    if (column == null) {
      return ListView(
        padding: CsLayout.inset(
          context,
          const EdgeInsets.fromLTRB(
            CsSpace.screen,
            CsSpace.s8,
            CsSpace.screen,
            CsSpace.s32,
          ),
        ),
        children: [
          player,
          const SizedBox(height: CsSpace.s16),
          ...details,
        ],
      );
    }
    return SafeArea(
      top: false,
      bottom: false,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Expanded(
            child: ListView(
              key: const Key('event.pictureColumn'),
              padding: EdgeInsetsDirectional.fromSTEB(
                CsSpace.s12,
                CsSpace.s8,
                0,
                safe.bottom,
              ),
              children: [player],
            ),
          ),
          SizedBox(
            width: column,
            child: CsLayout.area(
              context,
              BoxConstraints.tightFor(width: column),
              ListView(
                key: const Key('event.detailsColumn'),
                padding: EdgeInsets.fromLTRB(
                  CsSpace.s12,
                  CsSpace.s8,
                  CsSpace.s12,
                  safe.bottom + CsSpace.s12,
                ),
                children: details,
              ),
              removeStart: true,
              removeEnd: true,
            ),
          ),
        ],
      ),
    );
  }
}
