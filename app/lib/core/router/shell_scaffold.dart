import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

/// Tab scaffold: Cameras · History · Settings, switched by [shell]
/// ([CsTabsScaffold]).
class ShellScaffold extends StatelessWidget {
  const ShellScaffold({required this.shell, required this.body, super.key});

  final StatefulNavigationShell shell;

  /// The branch navigators, cross-fading ([FadeThroughBranches]).
  final Widget body;

  @override
  Widget build(BuildContext context) => CsTabsScaffold(
    index: shell.currentIndex,
    onSelect: (i) =>
        shell.goBranch(i, initialLocation: i == shell.currentIndex),
    body: body,
  );
}

/// The tabs around [body] (ADR 0108):
/// - compact windows (under 600): a bottom bar;
/// - medium and expanded (600 to 1199, phones in landscape too): a rail;
/// - large (1200 and up): the rail with its labels beside the icons.
///
/// The body is laid out as if the screen were the area beside the rail
/// ([CsLayout.area]), so pages center in it.
///
/// Beside an iPhone Duo's camera the tabs are iOS's own, at the foot of the
/// strip there ([SideStrip], ADR 0122): no bar and no rail at any width.
class CsTabsScaffold extends StatefulWidget {
  const CsTabsScaffold({
    required this.index,
    required this.onSelect,
    required this.body,
    super.key,
  });

  final int index;
  final ValueChanged<int> onSelect;
  final Widget body;

  @override
  State<CsTabsScaffold> createState() => _CsTabsScaffoldState();
}

class _CsTabsScaffoldState extends State<CsTabsScaffold>
    implements SideStripTabsSource {
  /// The body moves between the layouts with its state: turning or opening
  /// the phone keeps every tab, its scroll and a playing video.
  final GlobalKey _bodyKey = GlobalKey(debugLabel: 'tabs body');

  var _inStrip = false;

  @override
  final int serial = SideStrip.newSerial();

  void _followStrip({required bool inStrip}) {
    if (inStrip == _inStrip) return;
    _inStrip = inStrip;
    inStrip
        ? SideStrip.instance.addTabs(this)
        : SideStrip.instance.removeTabs(this);
  }

  @override
  void dispose() {
    _followStrip(inStrip: false);
    super.dispose();
  }

  @override
  int get selected => widget.index;

  @override
  ValueChanged<int> get onSelected => widget.onSelect;

  @override
  List<SideStripTab> readTabs() {
    final l = context.l10n;
    // iOS fills the picked one itself.
    return [
      (title: l.navCameras, icon: CsIcons.videoCamera, badge: null),
      (title: l.navHistory, icon: CsIcons.clockCounterClockwise, badge: null),
      (title: l.navSettings, icon: CsIcons.gear, badge: null),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final index = widget.index;
    final onSelect = widget.onSelect;
    final body = KeyedSubtree(key: _bodyKey, child: widget.body);
    final inStrip = SideStripScope.isActive(context);
    _followStrip(inStrip: inStrip);
    if (inStrip) return Scaffold(body: body);
    final l = context.l10n;
    final tabs = [
      (CsIcons.videoCamera, CsIconsFill.videoCamera, l.navCameras, 'cameras'),
      (
        CsIcons.clockCounterClockwise,
        CsIconsFill.clockCounterClockwise,
        l.navHistory,
        'history',
      ),
      (CsIcons.gear, CsIconsFill.gear, l.navSettings, 'settings'),
    ];
    final t = context.cs;
    final window = CsLayout.window(context);
    if (window >= CsWindow.medium) {
      final extended = window >= CsWindow.large;
      return Scaffold(
        body: Row(
          children: [
            DecoratedBox(
              key: const Key('tabs.rail'),
              decoration: BoxDecoration(
                color: t.colors.surfaceRaised,
                boxShadow: t.shadowSoft,
              ),
              child: SafeArea(
                right: false,
                child: NavigationRail(
                  selectedIndex: index,
                  onDestinationSelected: onSelect,
                  extended: extended,
                  // Labels beside the icons when extended, under them
                  // otherwise (the theme's default).
                  labelType: extended ? NavigationRailLabelType.none : null,
                  minExtendedWidth: 232,
                  // A desktop's rail: body-sized labels and larger icons,
                  // so the three tabs don't sit small in a tall window.
                  selectedLabelTextStyle: extended
                      ? t.text.body.copyWith(
                          color: t.colors.onPrimaryContainer,
                          fontWeight: FontWeight.w700,
                        )
                      : null,
                  unselectedLabelTextStyle: extended
                      ? t.text.body.copyWith(color: t.colors.inkMuted)
                      : null,
                  selectedIconTheme: extended
                      ? IconThemeData(
                          size: 26,
                          color: t.colors.onPrimaryContainer,
                        )
                      : null,
                  unselectedIconTheme: extended
                      ? IconThemeData(size: 26, color: t.colors.inkMuted)
                      : null,
                  destinations: [
                    for (final (icon, selected, label, key) in tabs)
                      NavigationRailDestination(
                        padding: extended
                            ? const EdgeInsets.symmetric(vertical: CsSpace.s6)
                            : null,
                        icon: KeyedSubtree(
                          key: Key('tab.$key'),
                          child: Icon(icon),
                        ),
                        selectedIcon: KeyedSubtree(
                          key: Key('tab.$key'),
                          child: Icon(selected),
                        ),
                        label: Text(label),
                      ),
                  ],
                ),
              ),
            ),
            Expanded(
              child: LayoutBuilder(
                builder: (context, box) =>
                    CsLayout.area(context, box, body, removeStart: true),
              ),
            ),
          ],
        ),
      );
    }
    return Scaffold(
      body: body,
      bottomNavigationBar: DecoratedBox(
        decoration: BoxDecoration(
          color: t.colors.surfaceRaised,
          boxShadow: [
            BoxShadow(
              color: t.colors.shadowTint.withValues(
                alpha: t.isDark ? 0.3 : 0.06,
              ),
              blurRadius: 16,
              offset: const Offset(0, -4),
            ),
          ],
        ),
        child: NavigationBar(
          selectedIndex: index,
          onDestinationSelected: (i) {
            if (i != index) CsHaptics.selection();
            onSelect(i);
          },
          animationDuration: CsMotion.of(context, CsMotion.base),
          destinations: [
            for (final (icon, selected, label, key) in tabs)
              NavigationDestination(
                key: Key('tab.$key'),
                icon: Icon(icon),
                selectedIcon: Icon(selected),
                label: label,
              ),
          ],
        ),
      ),
    );
  }
}

/// Like an IndexedStack (every tab keeps its state), but switching tabs is
/// a Material fade-through: the old tab fades out, the new one fades in
/// while growing from 96 %. Reduce motion: a plain cross-fade.
class FadeThroughBranches extends StatefulWidget {
  const FadeThroughBranches({
    required this.index,
    required this.children,
    super.key,
  });

  final int index;
  final List<Widget> children;

  @override
  State<FadeThroughBranches> createState() => _FadeThroughBranchesState();
}

class _FadeThroughBranchesState extends State<FadeThroughBranches>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(
    vsync: this,
    value: 1,
  );
  int? _previous;

  @override
  void didUpdateWidget(FadeThroughBranches old) {
    super.didUpdateWidget(old);
    if (old.index != widget.index) {
      _previous = old.index;
      _c.duration = CsMotion.of(context, CsMotion.base + CsMotion.fast);
      unawaited(
        _c.forward(from: 0).whenComplete(() {
          if (mounted) setState(() => _previous = null);
        }),
      );
    }
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final reduce = CsMotion.reduce(context);
    return AnimatedBuilder(
      animation: _c,
      builder: (context, _) {
        final t = _c.value;
        return Stack(
          fit: StackFit.expand,
          children: [
            for (final (i, child) in widget.children.indexed)
              _branch(i, child, t, reduce),
          ],
        );
      },
    );
  }

  Widget _branch(int i, Widget child, double t, bool reduce) {
    final current = i == widget.index;
    final leaving = i == _previous && _c.isAnimating;
    final visible = current || leaving;
    double opacity;
    var scale = 1.0;
    if (current) {
      opacity = reduce
          ? t
          : Curves.easeOut.transform(((t - 0.35) / 0.65).clamp(0, 1));
      if (!reduce) scale = 0.96 + 0.04 * Curves.easeOutCubic.transform(t);
    } else if (leaving) {
      opacity = reduce
          ? 1 - t
          : 1 - Curves.easeIn.transform((t / 0.35).clamp(0, 1));
    } else {
      opacity = 0;
    }
    return Offstage(
      offstage: !visible,
      child: TickerMode(
        enabled: visible,
        // Only the tab in view flies its Heroes: two tabs can show the
        // same page (a stale link lands on History over Cameras) and the
        // shell is one route, so a hidden tab's Hero would clash.
        child: HeroMode(
          enabled: current,
          child: IgnorePointer(
            ignoring: !current,
            child: Opacity(
              opacity: opacity,
              child: Transform.scale(scale: scale, child: child),
            ),
          ),
        ),
      ),
    );
  }
}
