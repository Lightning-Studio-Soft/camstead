import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/live/domain/live_grid.dart';
import 'package:camstead/features/live/live_module.dart';
import 'package:camstead/features/live/presentation/cubit/live_grid_cubit.dart';
import 'package:camstead/features/live/presentation/widgets/live_grid_picker.dart';
import 'package:camstead/features/live/presentation/widgets/live_grid_tile.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart' show DateFormat;

/// Several cameras live at once (ADR 0047): 2 × 2 on a phone, 3 × 3 on a
/// tablet, each on its sub stream with sound off. A tile opens that
/// camera's live view; back returns here.
class LiveGridScreen extends StatelessWidget {
  const LiveGridScreen({this.pictures = const {}, super.key});

  /// The cameras tab's latest pictures.
  final Map<String, Uint8List> pictures;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<LiveGridCubit>(
          param1: LiveGridArgs(
            hub: hub,
            maxTiles: LiveGridLayout.maxTilesFor(MediaQuery.sizeOf(context)),
            pictures: pictures,
          ),
        );
        unawaited(cubit.start());
        return cubit;
      },
      child: const LiveGridView(),
    ),
  );
}

class LiveGridView extends StatefulWidget {
  const LiveGridView({super.key});

  @override
  State<LiveGridView> createState() => _LiveGridViewState();
}

class _LiveGridViewState extends State<LiveGridView>
    with WidgetsBindingObserver {
  var _resumed = true;
  var _current = true;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  /// Sessions run only while the grid is on screen: the app in the
  /// foreground and no page over it (a tile's live view, an answered ring).
  void _sync() => unawaited(
    context.read<LiveGridCubit>().setVisible(visible: _resumed && _current),
  );

  /// The grid's page is on top. A sheet over it (Pick cameras) leaves it
  /// on screen: only a page pushed after it covers it.
  bool _onTop() {
    final route = ModalRoute.of(context);
    if (route == null || route.isCurrent) return true;
    final page = route.settings;
    final pages = Navigator.of(context).widget.pages;
    return page is Page<Object?> &&
        page.key != null &&
        pages.isNotEmpty &&
        pages.last.key == page.key;
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final current = _onTop();
    if (current != _current) {
      _current = current;
      _sync();
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState s) {
    final resumed = switch (s) {
      AppLifecycleState.paused ||
      AppLifecycleState.hidden ||
      AppLifecycleState.detached => false,
      AppLifecycleState.resumed => true,
      // Inactive (a system sheet, the switcher's first step): still shown.
      AppLifecycleState.inactive => _resumed,
    };
    if (resumed == _resumed) return;
    _resumed = resumed;
    _sync();
  }

  void _open(LiveTile tile) => unawaited(
    context.push(
      AppRoutes.camera(tile.id),
      extra: CameraViewArgs(camera: tile.camera, snapshot: tile.picture),
    ),
  );

  Future<void> _pick() async {
    final cubit = context.read<LiveGridCubit>();
    final s = cubit.state;
    final ids = await showLiveGridPicker(
      context,
      cameras: s.cameras,
      selection: s.selection,
      max: s.maxTiles,
    );
    if (ids != null && mounted) await cubit.pick(ids);
  }

  @override
  Widget build(
    BuildContext context,
  ) => BlocBuilder<LiveGridCubit, LiveGridState>(
    builder: (context, s) {
      final pad = CsLayout.inset(
        context,
        const EdgeInsets.symmetric(horizontal: CsSpace.screen),
        max: 1200,
      );
      return Scaffold(
        body: SafeArea(
          left: false,
          right: false,
          bottom: false,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _TopBar(state: s, onPick: s.cameras.isEmpty ? null : _pick),
              AnimatedSize(
                duration: CsMotion.of(context, CsMotion.base),
                curve: CsMotion.baseCurve,
                child: s.relayAsk || s.relayLimited
                    ? Padding(
                        padding: pad.add(
                          const EdgeInsets.only(bottom: CsSpace.s12),
                        ),
                        child: s.relayLimited
                            ? _RelayLimit(resetsAt: s.relayResetsAt)
                            : _RelayAsk(
                                warning: s.relayWarning,
                                onAll: context.read<LiveGridCubit>().allowRelay,
                              ),
                      )
                    : const SizedBox(width: double.infinity),
              ),
              Expanded(
                child: Padding(
                  padding: pad.add(const EdgeInsets.only(bottom: CsSpace.s16)),
                  child: _body(context, s),
                ),
              ),
            ],
          ),
        ),
      );
    },
  );

  Widget _body(BuildContext context, LiveGridState s) {
    final l = context.l10n;
    if (s.status == LiveGridStatus.failed) {
      return CsEmptyState(
        icon: CsIconsFill.wifiSlash,
        title: failureText(l, s.failure),
        actionLabel: l.commonRetry,
        actionKey: const Key('grid.retry'),
        onAction: () => unawaited(context.read<LiveGridCubit>().refresh()),
      );
    }
    final columns = LiveGridLayout.columnsFor(MediaQuery.sizeOf(context));
    if (s.status == LiveGridStatus.loading) {
      return _Tiles(
        columns: columns,
        count: s.maxTiles.clamp(1, 4),
        builder: (_) => CsSkeleton(
          height: double.infinity,
          radius: context.cs.radii.tileBr,
        ),
      );
    }
    if (s.tiles.isEmpty) {
      return CsEmptyState(
        key: const Key('grid.empty'),
        icon: CsIconsFill.squaresFour,
        title: s.failure == null ? l.liveGridEmpty : failureText(l, s.failure),
        actionLabel: s.cameras.isEmpty ? null : l.liveGridPick,
        actionKey: const Key('grid.emptyPick'),
        onAction: s.cameras.isEmpty ? null : () => unawaited(_pick()),
      );
    }
    return _Tiles(
      columns: columns,
      count: s.tiles.length,
      footer: CsFootnote(l.liveGridHint, key: const Key('grid.hint')),
      builder: (i) {
        final tile = s.tiles[i];
        return CsEntrance(
          index: i,
          child: LiveGridTileView(
            key: ValueKey('grid.tile.${tile.id}'),
            tile: tile,
            onTap: () => _open(tile),
          ),
        );
      },
    );
  }
}

/// [count] tiles, [columns] across, as large as fits (16:9), from the top.
class _Tiles extends StatelessWidget {
  const _Tiles({
    required this.columns,
    required this.count,
    required this.builder,
    this.footer,
  });

  final int columns;
  final int count;
  final Widget Function(int i) builder;

  /// One line under the tiles (its room is kept out of theirs).
  final Widget? footer;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      const gap = CsSpace.s8;
      final width = LiveGridLayout.tileWidth(
        box: footer == null
            ? box.biggest
            : Size(box.maxWidth, box.maxHeight - CsSpace.s40),
        count: count,
        columns: columns,
        gap: gap,
      );
      final across = columns.clamp(1, count);
      return SingleChildScrollView(
        child: Center(
          child: SizedBox(
            width: width * across + gap * (across - 1),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Wrap(
                  spacing: gap,
                  runSpacing: gap,
                  children: [
                    for (var i = 0; i < count; i++)
                      SizedBox(
                        width: width,
                        height: width * 9 / 16,
                        child: builder(i),
                      ),
                  ],
                ),
                ?footer,
              ],
            ),
          ),
        ),
      );
    },
  );
}

class _TopBar extends StatelessWidget {
  const _TopBar({required this.state, required this.onPick});
  final LiveGridState state;
  final VoidCallback? onPick;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Padding(
      padding: CsLayout.inset(
        context,
        const EdgeInsets.fromLTRB(
          CsSpace.s4,
          CsSpace.s4,
          CsSpace.s8,
          CsSpace.s8,
        ),
        max: 1200,
      ),
      child: SideStripButtons(
        leading: IconButton(
          key: const Key('grid.back'),
          tooltip: l.commonBack,
          icon: const Icon(CsIcons.arrowLeft),
          onPressed: () => context.pop(),
        ),
        actions: [
          IconButton(
            key: const Key('grid.pick'),
            tooltip: l.liveGridPick,
            icon: const Icon(CsIcons.slidersHorizontal),
            onPressed: onPick,
          ),
        ],
        builder: (context, buttons) => Row(
          children: [
            ?buttons.leading,
            SizedBox(
              width: buttons.inStrip
                  ? SideStripScope.leftMargin(context, CsSpace.s16) - CsSpace.s4
                  : CsSpace.s4,
            ),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    l.liveGridTitle,
                    style: t.text.headline,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  if (state.tiles.isNotEmpty)
                    Text(
                      l.liveGridCount(state.tiles.length),
                      key: const Key('grid.count'),
                      style: t.text.caption,
                    ),
                ],
              ),
            ),
            ...buttons.actions,
          ],
        ),
      ),
    );
  }
}

/// Away over Camstead's metered relay: one tile plays; the rest wait.
class _RelayAsk extends StatelessWidget {
  const _RelayAsk({required this.warning, required this.onAll});
  final bool warning;
  final VoidCallback onAll;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('grid.relayAsk'),
      flat: true,
      padding: const EdgeInsets.all(CsSpace.s16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(
                CsIconsFill.cloud,
                color: warning ? t.colors.warning : t.colors.primary,
              ),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      warning ? l.liveRelayWarning : l.liveGridRelayTitle,
                      style: t.text.label,
                    ),
                    Text(l.liveGridRelayHelper, style: t.text.caption),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s12),
          CsButton(
            key: const Key('grid.relayAll'),
            label: l.liveGridRelayAll,
            icon: CsIconsBold.play,
            expand: false,
            size: CsButtonSize.compact,
            onPressed: onAll,
          ),
        ],
      ),
    );
  }
}

/// The relay allowance is used up: what still plays goes on, the rest
/// wait for the reset.
class _RelayLimit extends StatelessWidget {
  const _RelayLimit({required this.resetsAt});
  final DateTime? resetsAt;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final at = resetsAt;
    return CsCard(
      key: const Key('grid.relayLimit'),
      flat: true,
      padding: const EdgeInsets.all(CsSpace.s16),
      child: Row(
        children: [
          Icon(CsIconsFill.hourglassMedium, color: t.colors.warning),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(l.errorRelayLimit, style: t.text.label),
                if (at != null)
                  Text(
                    l.liveRelayResets(
                      DateFormat.MMMd(
                        Localizations.localeOf(context).toString(),
                      ).format(at.toUtc()),
                    ),
                    style: t.text.caption,
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
