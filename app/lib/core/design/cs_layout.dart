import 'dart:math' as math;

import 'package:flutter/widgets.dart';

/// The window's width class (ADR 0108), Material's breakpoints.
enum CsWindow {
  /// Under 600: phones in portrait. The bottom bar, one pane.
  compact,

  /// 600 to 839: phones in landscape, small tablets, a tablet in Split
  /// View. The rail, one pane.
  medium,

  /// 840 to 1199: tablets in landscape, desktop windows. The rail, two
  /// panes (`CsListDetail`).
  expanded,

  /// 1200 and up: large tablets and desktops. The rail with labels, two
  /// panes even at 2× text.
  large;

  bool operator >=(CsWindow other) => index >= other.index;

  static CsWindow ofWidth(double width) => switch (width) {
    < CsLayout.medium => compact,
    < CsLayout.expanded => medium,
    < CsLayout.large => expanded,
    _ => large,
  };
}

/// Layout on wide screens (tablets, landscape, desktops). Phones keep the
/// padding they ask for; wider screens center content in a readable column
/// while backgrounds and scrolling stay full width.
abstract final class CsLayout {
  /// Widest a column of content gets.
  static const double maxContent = 720;

  /// Narrower column for short focused pages (welcome, pairing).
  static const double maxFocused = 520;

  /// Widest a page with two columns of its own gets (Camera settings on a
  /// wide window).
  static const double maxWide = 1080;

  /// A page's own side column, beside its main one.
  static const double sideColumn = 340;

  /// The breakpoints of [CsWindow].
  static const double medium = 600;
  static const double expanded = 840;
  static const double large = 1200;

  /// Below this height a window is "compact height" (a phone in
  /// landscape): one pane, whatever its width.
  static const double compactHeight = 480;

  /// The window's class. Inside the shell and in a pane this is still the
  /// whole window's ([CsWindowScope]); [MediaQuery]'s size is the area's.
  static CsWindow window(BuildContext context) =>
      CsWindow.ofWidth(windowSize(context).width);

  /// The whole window's size (the shell and panes narrow [MediaQuery]'s).
  static Size windowSize(BuildContext context) =>
      CsWindowScope.maybeSizeOf(context) ?? MediaQuery.sizeOf(context);

  /// The tabs move from the bottom bar to a side rail.
  static bool hasRail(BuildContext context) =>
      window(context) >= CsWindow.medium;

  /// [base] with its sides widened so the content between is at most [max]
  /// wide and centered, and clear of the camera on a phone's side
  /// (ADR 0122). Page padding only (not inside cards or sheets). Reads
  /// [MediaQuery], which the shell and each pane narrow to their own area;
  /// a SafeArea between [context] and the padding leaves the sides to this.
  static EdgeInsetsGeometry inset(
    BuildContext context,
    EdgeInsetsGeometry base, {
    double max = maxContent,
  }) {
    final width = MediaQuery.sizeOf(context).width;
    final safe = MediaQuery.paddingOf(context);
    final extra = math.max(0, (width - base.horizontal - max) / 2).toDouble();
    final left = math.max(extra, safe.left);
    final right = math.max(extra, safe.right);
    if (left == 0 && right == 0) return base;
    return base.add(EdgeInsets.only(left: left, right: right));
  }

  /// [child] laid out as if the screen were [box] wide: [MediaQuery]'s size
  /// becomes the area's, and the sides given lose their padding (the
  /// rail or the other pane is there, not the screen's edge). The window's
  /// own size stays readable through [window].
  static Widget area(
    BuildContext context,
    BoxConstraints box,
    Widget child, {
    bool removeStart = false,
    bool removeEnd = false,
  }) {
    final mq = MediaQuery.of(context);
    final rtl = Directionality.of(context) == TextDirection.rtl;
    final removeLeft = rtl ? removeEnd : removeStart;
    final removeRight = rtl ? removeStart : removeEnd;
    EdgeInsets trim(EdgeInsets e) =>
        e.copyWith(left: removeLeft ? 0 : null, right: removeRight ? 0 : null);
    return CsWindowScope(
      size: windowSize(context),
      child: MediaQuery(
        data: mq.copyWith(
          size: Size(box.maxWidth, mq.size.height),
          padding: trim(mq.padding),
          viewPadding: trim(mq.viewPadding),
        ),
        child: child,
      ),
    );
  }
}

/// The whole window's size, kept for [CsLayout.window] below a place that
/// narrows [MediaQuery] to an area (the shell beside its rail, a pane).
class CsWindowScope extends InheritedWidget {
  const CsWindowScope({required this.size, required super.child, super.key});

  final Size size;

  static Size? maybeSizeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<CsWindowScope>()?.size;

  @override
  bool updateShouldNotify(CsWindowScope old) => old.size != size;
}

/// Centers [child] in a column at most [maxWidth] wide.
class CsMaxWidth extends StatelessWidget {
  const CsMaxWidth({
    required this.child,
    this.maxWidth = CsLayout.maxContent,
    super.key,
  });

  final Widget child;
  final double maxWidth;

  @override
  Widget build(BuildContext context) => Center(
    heightFactor: 1,
    child: ConstrainedBox(
      constraints: BoxConstraints(maxWidth: maxWidth),
      child: child,
    ),
  );
}
