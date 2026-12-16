import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/widgets/today_card.dart';
import 'package:camstead/features/events/domain/event_filter.dart';
import 'package:camstead/features/events/presentation/screens/event_detail_screen.dart';
import 'package:camstead/features/events/presentation/widgets/event_tile.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_pick.dart';
import 'package:camstead/features/history/presentation/cubit/history_search_cubit.dart';
import 'package:camstead/features/history/presentation/screens/clip_player_screen.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/timeline_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class HistoryScreen extends StatelessWidget {
  const HistoryScreen({super.key, this.cameraId});

  /// Opens showing only this camera.
  final String? cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => MultiBlocProvider(
      providers: [
        BlocProvider(
          create: (_) {
            final cubit = GetIt.I<HistoryCubit>(param1: hub);
            unawaited(cubit.start(cameraId: cameraId));
            return cubit;
          },
        ),
        // The clip or event open beside the list (two panes, ADR 0108).
        BlocProvider(create: (_) => HistoryPick()),
        // Cloud AI (ADR 0116): captions and the Today card, when on.
        if (GetIt.I.isRegistered<CloudAiCubit>())
          BlocProvider<CloudAiCubit>(
            create: (_) {
              final ai = GetIt.I<CloudAiCubit>(param1: hub);
              unawaited(ai.load());
              return ai;
            },
          ),
        // Events by what they show (ADR 0113).
        BlocProvider(create: (_) => HistorySearchCubit(hub)),
      ],
      child: HistoryPanes(hub: hub),
    ),
  );
}

/// History and, on a wide window, the clip or event open beside it
/// ([CsListDetail]).
class HistoryPanes extends StatelessWidget {
  const HistoryPanes({required this.hub, this.player, super.key});
  final HubRepository hub;

  /// The clip player beside the list; [ClipPlayerScreen] by default
  /// (goldens give a seeded one).
  final Widget Function(ClipRouteArgs args)? player;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final pick = context.watch<HistoryPick>();
    final cubit = context.read<HistoryCubit>();
    final open = pick.state;
    return CsListDetail(
      list: HistoryView(hub: hub),
      detail: switch (open) {
        final ClipRouteArgs a => KeyedSubtree(
          key: ValueKey('pane.clip.${a.clip.id}'),
          child: player?.call(a) ?? ClipPlayerScreen(args: a),
        ),
        final EventRouteArgs a => EventDetailScreen(
          key: ValueKey('pane.event.${a.event.id}'),
          args: a,
        ),
        _ => null,
      },
      empty: CsEmptyState.empty(
        key: const Key('history.pickOne'),
        icon: CsIconsFill.filmStrip,
        title: l.panesClipTitle,
        helper: l.panesClipHelper,
      ),
      // Deleted there: it folds away here too.
      onClose: ([result]) {
        if (result == true) {
          switch (open) {
            case final ClipRouteArgs a:
              cubit.clipDeleted(a.clip.id);
            case final EventRouteArgs a:
              cubit.eventRemoved(a.event.id);
          }
        }
        pick.clear();
      },
    );
  }
}

/// History: every clip (and events without video) by day, or only the
/// saved clips. New clips slide in live; deleted ones fold away.
class HistoryView extends StatelessWidget {
  const HistoryView({required this.hub, super.key});
  final HubRepository hub;

  String _filterLabel(BuildContext context, EventFilter f) {
    final l = context.l10n;
    return switch (f) {
      EventFilter.all => l.eventsAll,
      EventFilter.people => l.kindPeople,
      EventFilter.pets => l.kindPets,
      EventFilter.crying => l.kindCry,
      EventFilter.sounds => l.kindSounds,
      EventFilter.motion => l.kindMotion,
    };
  }

  /// [all]: "All cameras" is a choice (not on the timeline, one camera's).
  Future<void> _pickCamera(
    BuildContext context,
    HistoryState s, {
    bool all = true,
  }) async {
    final cubit = context.read<HistoryCubit>();
    final l = context.l10n;
    final picked = await showCsSheet<String>(
      context,
      title: l.eventsCameraTitle,
      builder: (ctx) => CsGroup(
        children: [
          if (all)
            CsRow(
              key: const Key('history.camera.all'),
              icon: CsIconsFill.squaresFour,
              title: l.eventsAllCameras,
              trailing: s.cameraId == null
                  ? Icon(CsIconsFill.checkCircle, color: ctx.cs.colors.primary)
                  : null,
              onTap: () => Navigator.of(ctx).pop(''),
            ),
          for (final c in s.cameras.values)
            CsRow(
              key: Key('history.camera.${c.id}'),
              icon: CsIconsFill.videoCamera,
              title: c.name,
              trailing: s.cameraId == c.id
                  ? Icon(CsIconsFill.checkCircle, color: ctx.cs.colors.primary)
                  : null,
              onTap: () => Navigator.of(ctx).pop(c.id),
            ),
        ],
      ),
    );
    if (picked != null) await cubit.setCamera(picked.isEmpty ? null : picked);
  }

  /// Beside the list on a wide window (ADR 0108); else today's page, and
  /// the pick is cleared (a window that widens under it shows no double).
  bool _pick(BuildContext context, Object args) {
    final pick = context.read<HistoryPick?>();
    if (pick != null && CsListDetail.twoPanes(context)) {
      pick.select(args);
      return true;
    }
    pick?.clear();
    return false;
  }

  /// A clip's line: the first of its events with a caption, Cloud AI's
  /// over the hub's own (contracts/ai.md).
  static String? _clipCaption(BuildContext context, List<HubEvent> events) {
    final cloud = context.select<CloudAiCubit?, EventCaption?>((c) {
      final captions = c?.state.captions ?? const {};
      return events.map((e) => captions[e.id]).nonNulls.firstOrNull;
    });
    return pickCaption(
      cloud: cloud,
      hub: switch (events.map((e) => e.ai?.caption).nonNulls.firstOrNull) {
        final text? => EventCaption(text: text, source: CaptionSource.hub),
        null => null,
      },
    );
  }

  Widget _item(
    BuildContext context,
    HistoryState s,
    HistoryItem item,
    int i,
    String? open,
  ) {
    final cubit = context.read<HistoryCubit>();
    final Widget tile = switch (item) {
      // A Builder: the caption is selected per card, not from the list.
      ClipItem(:final clip) => Builder(
        builder: (context) => ClipCard(
          hub: hub,
          clip: clip,
          cameraName: s.cameras[clip.cameraId]?.name,
          caption: _clipCaption(context, s.feed.eventsOf(clip)),
          selected: open == clip.id,
          onTap: () async {
            final args = ClipRouteArgs(
              clip: clip,
              cameraName: s.cameras[clip.cameraId]?.name,
            );
            if (_pick(context, args)) return;
            final deleted = await context.push<bool>(
              AppRoutes.clip(clip.id),
              extra: args,
            );
            if (deleted ?? false) cubit.clipDeleted(clip.id);
          },
        ),
      ),
      // A Builder: the caption is selected per tile, not from the list.
      EventItem(:final event) => Builder(
        builder: (context) => EventTile(
          hub: hub,
          event: event,
          compact: true,
          cameraName: s.cameras[event.cameraId]?.name,
          // Cloud AI's line wins over the hub's own (contracts/ai.md).
          caption: pickCaption(
            cloud: context.select<CloudAiCubit?, EventCaption?>(
              (c) => c?.state.captions[event.id],
            ),
          ),
          selected: open == event.id,
          onTap: () async {
            final args = EventRouteArgs(event: event);
            if (_pick(context, args)) return;
            final deleted = await context.push<bool>(
              AppRoutes.event(event.id),
              extra: args,
            );
            if (deleted ?? false) cubit.eventRemoved(event.id);
          },
        ),
      ),
    };
    final padded = Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s12),
      child: tile,
    );
    if (s.leaving.contains(item.id)) {
      return FoldAway(
        key: ValueKey('leaving.${item.id}'),
        onDone: () => cubit.gone(item.id),
        child: padded,
      );
    }
    if (s.fresh.contains(item.id)) {
      return GrowIn(
        key: ValueKey('fresh.${item.id}'),
        onDone: () => cubit.markSeen(item.id),
        child: padded,
      );
    }
    return CsEntrance(key: ValueKey(item.id), index: i, child: padded);
  }

  /// "No history from Backyard" when this phone may look back at some of
  /// its cameras but not all (ADR 0046); null otherwise.
  String? _historyOffLine(AppLocalizations l, HistoryState s) {
    if (s.cameraId != null || s.status == HistoryStatus.failed) return null;
    final off = [
      for (final c in s.cameras.values)
        if (!hub.permissionsOn(c.id).history) c,
    ];
    if (off.isEmpty || off.length == s.cameras.length) return null;
    return off.length == 1
        ? l.perCameraNoHistoryFrom(off.single.name)
        : l.perCameraNoHistoryCount(off.length);
  }

  /// What a search found, in the feed's place (ADR 0113).
  List<Widget> _searchResults(
    BuildContext context,
    HistoryState s,
    HistorySearchState search,
    EdgeInsetsGeometry pad,
    String? open,
  ) {
    final t = context.cs;
    final l = context.l10n;
    final found = search.result;
    if (found == null && search.status == HistorySearchStatus.loading) {
      return [
        SliverPadding(
          padding: pad,
          sliver: SliverList.separated(
            itemCount: 3,
            separatorBuilder: (_, _) => const SizedBox(height: CsSpace.s12),
            itemBuilder: (_, _) =>
                CsSkeleton(height: 64, radius: t.radii.cardBr),
          ),
        ),
      ];
    }
    if (found == null) {
      return [
        SliverFillRemaining(
          hasScrollBody: false,
          child: CsEmptyState(
            key: const Key('history.search.failed'),
            icon: CsIconsFill.warningCircle,
            title: failureText(l, search.failure),
            actionLabel: l.commonRetry,
            onAction: () => unawaited(
              context.read<HistorySearchCubit>().search(
                search.query,
                cameraId: s.cameraId,
              ),
            ),
          ),
        ),
      ];
    }
    if (found.results.isEmpty) {
      return [
        SliverFillRemaining(
          hasScrollBody: false,
          child: CsEmptyState(
            key: const Key('history.search.none'),
            icon: CsIconsFill.magnifyingGlass,
            title: l.historySearchNone,
            helper: l.historySearchNoneHint,
          ),
        ),
      ];
    }
    return [
      SliverPadding(
        padding: pad.add(const EdgeInsets.only(bottom: CsSpace.s12)),
        sliver: SliverToBoxAdapter(
          child: CsNotice(
            found.by == SearchBy.pictures
                ? l.historySearchByPictures
                : l.historySearchByWords,
            icon: CsIconsFill.sparkle,
            key: Key('history.search.by.${found.by}'),
          ),
        ),
      ),
      SliverPadding(
        padding: pad,
        sliver: SliverList.builder(
          key: const Key('history.search.results'),
          itemCount: found.results.length,
          itemBuilder: (context, i) =>
              _item(context, s, EventItem(found.results[i].event), i, open),
        ),
      ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<HistoryCubit>();
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    // The clip or event open beside the list (two panes).
    final picked = switch (context.watch<HistoryPick?>()?.state) {
      final ClipRouteArgs a => a.clip.id,
      final EventRouteArgs a => a.event.id,
      _ => null,
    };
    final open = CsListDetail.twoPanes(context) ? picked : null;
    // Search, when History was given one (HistoryScreen gives it).
    final searching = context.read<HistorySearchCubit?>() != null;
    final search = searching
        ? context.select<HistorySearchCubit, HistorySearchState>((c) => c.state)
        : const HistorySearchState();
    return BlocBuilder<HistoryCubit, HistoryState>(
      builder: (context, s) {
        final pad = CsLayout.inset(
          context,
          const EdgeInsets.symmetric(horizontal: CsSpace.screen),
        );
        final groups = groupItemsByDay(s.items);
        final cameraName = s.cameraId == null
            ? null
            : s.cameras[s.cameraId]?.name;
        final saved = s.mode == HistoryMode.saved;
        final someOff = _historyOffLine(l, s);
        return Scaffold(
          body: SafeArea(
            left: false,
            right: false,
            bottom: false,
            child: NotificationListener<ScrollNotification>(
              onNotification: (n) {
                if (n.metrics.extentAfter < 800) unawaited(cubit.loadMore());
                return false;
              },
              child: RefreshIndicator(
                // Captions written since come with it (Cloud AI).
                onRefresh: () => Future.wait([
                  cubit.refresh(),
                  ?context.read<CloudAiCubit?>()?.refresh(),
                ]),
                child: CustomScrollView(
                  key: const Key('history.list'),
                  physics: const AlwaysScrollableScrollPhysics(),
                  slivers: [
                    SliverPadding(
                      padding: pad.add(
                        const EdgeInsets.only(
                          top: CsSpace.s12,
                          bottom: CsSpace.s12,
                        ),
                      ),
                      sliver: SliverToBoxAdapter(
                        child: Text(l.historyTitle, style: t.text.display),
                      ),
                    ),
                    SliverPadding(
                      padding: pad.add(
                        const EdgeInsets.only(bottom: CsSpace.s12),
                      ),
                      sliver: SliverToBoxAdapter(
                        child: CsSegmented<HistoryMode>(
                          key: const Key('history.mode'),
                          selected: s.mode,
                          onChanged: (m) => unawaited(cubit.setMode(m)),
                          segments: [
                            CsSegment(
                              value: HistoryMode.all,
                              label: l.historyAll,
                              icon: CsIcons.clockCounterClockwise,
                            ),
                            CsSegment(
                              value: HistoryMode.saved,
                              label: l.historySaved,
                              icon: CsIcons.bookmarkSimple,
                            ),
                            CsSegment(
                              value: HistoryMode.timeline,
                              label: l.historyTimeline,
                              icon: CsIcons.chartBarHorizontal,
                              key: const Key('history.mode.timeline'),
                            ),
                          ],
                        ),
                      ),
                    ),
                    if (searching && s.mode == HistoryMode.all)
                      SliverPadding(
                        padding: pad.add(
                          const EdgeInsets.only(bottom: CsSpace.s12),
                        ),
                        sliver: SliverToBoxAdapter(
                          child: HistorySearchField(cameraId: s.cameraId),
                        ),
                      ),
                    if (s.mode == HistoryMode.timeline)
                      ..._timeline(context, s, pad)
                    else if (s.mode == HistoryMode.all && search.active)
                      ..._searchResults(context, s, search, pad, open)
                    else ...[
                      SliverToBoxAdapter(
                        child: CsFadeEnd(
                          child: SingleChildScrollView(
                            scrollDirection: Axis.horizontal,
                            padding: pad,
                            child: Row(
                              children: [
                                for (final f in EventFilter.values) ...[
                                  CsChip(
                                    key: Key('history.filter.${f.name}'),
                                    label: _filterLabel(context, f),
                                    selected: s.filter == f,
                                    onTap: () => unawaited(cubit.setFilter(f)),
                                  ),
                                  const SizedBox(width: CsSpace.s8),
                                ],
                                CsChip(
                                  key: const Key('history.camera'),
                                  label: cameraName ?? l.eventsAllCameras,
                                  icon: CsIcons.videoCamera,
                                  trailingIcon: CsIconsBold.caretDown,
                                  selected: s.cameraId != null,
                                  onTap: () =>
                                      unawaited(_pickCamera(context, s)),
                                ),
                              ],
                            ),
                          ),
                        ),
                      ),
                      // Cloud AI's summary of the day (ADR 0116).
                      if (!saved)
                        SliverPadding(
                          padding: pad,
                          sliver: const SliverToBoxAdapter(
                            child: TodayCard(top: CsSpace.s12),
                          ),
                        ),
                      // Per camera (ADR 0046): the cameras left out.
                      if (someOff != null)
                        SliverPadding(
                          padding: pad.add(
                            const EdgeInsets.only(top: CsSpace.s12),
                          ),
                          sliver: SliverToBoxAdapter(
                            child: CsNotice(
                              someOff,
                              icon: CsIconsFill.lockKey,
                              key: const Key('history.someOff'),
                            ),
                          ),
                        ),
                      if (saved && s.storage != null)
                        SliverPadding(
                          padding: pad.add(
                            const EdgeInsets.only(top: CsSpace.s16),
                          ),
                          sliver: SliverToBoxAdapter(
                            child: CsEntrance(
                              child: StorageCard(storage: s.storage!),
                            ),
                          ),
                        ),
                      const SliverToBoxAdapter(
                        child: SizedBox(height: CsSpace.s8),
                      ),
                      if (s.status == HistoryStatus.loading)
                        SliverPadding(
                          padding: pad.add(
                            const EdgeInsets.only(top: CsSpace.s8),
                          ),
                          sliver: SliverList.separated(
                            itemCount: 3,
                            separatorBuilder: (_, _) =>
                                const SizedBox(height: CsSpace.s12),
                            itemBuilder: (_, _) => AspectRatio(
                              aspectRatio: 1.35,
                              child: CsSkeleton(
                                height: double.infinity,
                                radius: t.radii.cardBr,
                              ),
                            ),
                          ),
                        )
                      else if (s.status == HistoryStatus.failed &&
                          s.failure?.code == HistoryCubit.historyOffCode)
                        // Share device v2 (ADR 0042): off for this phone.
                        SliverFillRemaining(
                          hasScrollBody: false,
                          child: CsEmptyState(
                            key: const Key('history.off'),
                            icon: CsIconsFill.lockKey,
                            title: l.shareDeviceHistoryOff,
                            helper: l.shareDeviceHistoryOffHelper,
                          ),
                        )
                      else if (s.status == HistoryStatus.failed)
                        SliverFillRemaining(
                          hasScrollBody: false,
                          child: CsEmptyState(
                            // Outside a guest's hours isn't a lost connection.
                            icon: switch (s.failure?.kind) {
                              FailureKind.outsideHours => CsIconsFill.clockUser,
                              FailureKind.offline => CsIconsFill.wifiSlash,
                              _ => CsIconsFill.warningCircle,
                            },
                            title: failureText(l, s.failure),
                            actionLabel: l.commonRetry,
                            onAction: () => unawaited(cubit.refresh()),
                          ),
                        )
                      else if (s.items.isEmpty)
                        SliverFillRemaining(
                          hasScrollBody: false,
                          child: CsEmptyState.empty(
                            icon: saved
                                ? CsIconsFill.bookmarkSimple
                                : CsIconsFill.moonStars,
                            key: Key(
                              saved ? 'history.savedEmpty' : 'history.quiet',
                            ),
                            title: saved
                                ? l.historySavedEmpty
                                : l.historyQuietTitle,
                            helper: saved
                                ? l.historySavedEmptyHelper
                                : l.historyQuietHelper,
                            // Nothing yet: the cameras are one tap away.
                            actionLabel: saved ? null : l.historyQuietAction,
                            actionKey: const Key('history.quiet.watch'),
                            onAction: saved
                                ? null
                                : () => context.go(AppRoutes.cameras),
                          ),
                        )
                      else
                        for (final (day, items) in groups) ...[
                          SliverPadding(
                            padding: pad.add(
                              const EdgeInsets.only(
                                top: CsSpace.s12,
                                bottom: CsSpace.s8,
                              ),
                            ),
                            sliver: SliverToBoxAdapter(
                              child: Semantics(
                                header: true,
                                child: Text(
                                  dayLabel(l, day, now, locale),
                                  style: t.text.label.copyWith(
                                    color: t.colors.inkMuted,
                                  ),
                                ),
                              ),
                            ),
                          ),
                          SliverPadding(
                            padding: pad,
                            sliver: SliverList.builder(
                              itemCount: items.length,
                              itemBuilder: (context, i) =>
                                  _item(context, s, items[i], i, open),
                            ),
                          ),
                        ],
                      SliverToBoxAdapter(
                        child: Padding(
                          padding: const EdgeInsets.symmetric(
                            vertical: CsSpace.s24,
                          ),
                          child: Center(
                            child: s.loadingMore
                                ? SizedBox.square(
                                    dimension: 22,
                                    child: CircularProgressIndicator(
                                      strokeWidth: 2.4,
                                      color: t.colors.primary,
                                    ),
                                  )
                                : s.items.isNotEmpty && !s.hasMore
                                ? Text(l.eventsEnd, style: t.text.caption)
                                : const SizedBox.shrink(),
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
  }

  /// History → Timeline: one camera's day (ADR 0036), the camera to pick,
  /// the first one until then.
  List<Widget> _timeline(
    BuildContext context,
    HistoryState s,
    EdgeInsetsGeometry pad,
  ) {
    final l = context.l10n;
    final cameraId = s.cameraId ?? s.cameras.keys.firstOrNull;
    final name = cameraId == null ? null : s.cameras[cameraId]?.name;
    final t = context.cs;
    return [
      // No cameras, nothing to pick: no chip.
      if (s.cameras.isNotEmpty)
        SliverToBoxAdapter(
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            padding: pad,
            child: Row(
              children: [
                CsChip(
                  key: const Key('history.timeline.camera'),
                  label: name ?? l.eventsAllCameras,
                  icon: CsIcons.videoCamera,
                  trailingIcon: CsIconsBold.caretDown,
                  selected: true,
                  onTap: () => unawaited(_pickCamera(context, s, all: false)),
                ),
              ],
            ),
          ),
        ),
      SliverPadding(
        padding: pad.add(
          const EdgeInsets.only(top: CsSpace.s16, bottom: CsSpace.s40),
        ),
        sliver: SliverToBoxAdapter(
          child: cameraId == null
              ? switch (s.camerasStatus) {
                  HistoryStatus.loading => CsSkeleton(
                    height: 160,
                    radius: t.radii.cardBr,
                  ),
                  // The list didn't load: why, and Retry.
                  HistoryStatus.failed => CsEmptyState(
                    key: const Key('history.timeline.failed'),
                    icon: CsIconsFill.warningCircle,
                    title: failureText(l, s.camerasFailure),
                    actionLabel: l.commonRetry,
                    onAction: () =>
                        unawaited(context.read<HistoryCubit>().refresh()),
                  ),
                  HistoryStatus.ready => CsEmptyState.empty(
                    icon: CsIconsFill.videoCamera,
                    title: l.timelineNoCameras,
                  ),
                }
              : TimelineSection(
                  hub: hub,
                  cameraId: cameraId,
                  phone: phoneOnlyActive(),
                ),
        ),
      ),
    ];
  }
}

/// History's search field: searches on submit, clears with its button.
class HistorySearchField extends StatefulWidget {
  const HistorySearchField({this.cameraId, super.key});

  /// The camera History shows, or null for all.
  final String? cameraId;

  @override
  State<HistorySearchField> createState() => _HistorySearchFieldState();
}

class _HistorySearchFieldState extends State<HistorySearchField> {
  // Back on History: the words still searched.
  late final _controller = TextEditingController(
    text: context.read<HistorySearchCubit>().state.query,
  );

  @override
  void didUpdateWidget(HistorySearchField old) {
    super.didUpdateWidget(old);
    // Another camera: the same words, searched again.
    if (old.cameraId != widget.cameraId && _controller.text.trim().isNotEmpty) {
      _search(_controller.text);
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _search(String words) => unawaited(
    context.read<HistorySearchCubit>().search(words, cameraId: widget.cameraId),
  );

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return ValueListenableBuilder(
      valueListenable: _controller,
      builder: (context, value, _) => TextField(
        key: const Key('history.search'),
        controller: _controller,
        textInputAction: TextInputAction.search,
        decoration: InputDecoration(
          hintText: l.historySearchHint,
          prefixIcon: const Icon(CsIcons.magnifyingGlass),
          suffixIcon: value.text.isEmpty
              ? null
              : IconButton(
                  key: const Key('history.search.clear'),
                  tooltip: l.historySearchClear,
                  icon: const Icon(CsIcons.x),
                  onPressed: () {
                    _controller.clear();
                    context.read<HistorySearchCubit>().clear();
                  },
                ),
        ),
        onChanged: (v) {
          if (v.trim().isEmpty) context.read<HistorySearchCubit>().clear();
        },
        onSubmitted: _search,
      ),
    );
  }
}
