import 'package:camstead/core/design/cs_layout.dart';
import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// What a tab shows beside its list ([CsListDetail]): a camera, a clip, a
/// settings page. A small cubit, not a route, so the routes stay as they are
/// and a phone pushes today's page (ADR 0108).
class CsSelection<T> extends Cubit<T?> {
  CsSelection([super.initialState]);

  void select(T? value) => emit(value);
  void clear() => emit(null);
}

/// A list and, beside it, the selected item's page (ADR 0108):
/// - two panes from [CsWindow.expanded] (from [CsWindow.large] at 2× text
///   or more), and never in a window under [CsLayout.compactHeight];
/// - otherwise the list alone, where a tap pushes the page as on a phone
///   (callers ask [twoPanes]);
/// - a window that narrows under an open page (a tablet turned, a foldable
///   folded, Split View) keeps the page, alone, with the same state (a
///   live video goes on); closing it shows the list.
///
/// Each pane narrows [MediaQuery] to its own width ([CsLayout.area]), so
/// [CsLayout.inset] centers within it and grids count their columns from
/// it. The page gets a [CsPane]: [closePage] clears the selection there
/// instead of popping a route, and Esc does the same.
class CsListDetail extends StatefulWidget {
  const CsListDetail({
    required this.list,
    required this.detail,
    required this.empty,
    required this.onClose,
    super.key,
  });

  final Widget list;

  /// The selected item's page (keyed by the item), or null.
  final Widget? detail;

  /// Beside the list while nothing is selected.
  final Widget empty;

  /// Clears the selection: Esc, or the page closing itself ([closePage])
  /// with what it would have popped with.
  final void Function([Object? result]) onClose;

  /// Whether this window shows the list and the page side by side.
  static bool twoPanes(BuildContext context) {
    final size = CsLayout.windowSize(context);
    if (size.height < CsLayout.compactHeight) return false;
    return CsWindow.ofWidth(size.width) >=
        (_bigText(context) ? CsWindow.large : CsWindow.expanded);
  }

  static bool _bigText(BuildContext context) =>
      MediaQuery.textScalerOf(context).scale(16) / 16 >= 2;

  /// The list pane's width in an area [width] wide.
  static double listWidth(double width, {required bool bigText}) =>
      (width * 0.4).clamp(320, bigText ? 480 : 400).toDouble();

  /// The open pages' closers, newest last, for Esc ([closeTopPane]).
  static final List<VoidCallback> _open = [];

  /// Whether a page is open in a list's pane on screen.
  static bool get hasOpenPane => _open.isNotEmpty;

  /// Closes the page open in a list's pane on screen, if there is one: Esc
  /// when no route is above the tabs. True when one closed.
  static bool closeTopPane() {
    if (_open.isEmpty) return false;
    _open.last();
    return true;
  }

  @override
  State<CsListDetail> createState() => _CsListDetailState();
}

class _CsListDetailState extends State<CsListDetail> {
  /// Moves the open page between the two layouts without losing its state.
  GlobalKey _pageKey = GlobalKey(debugLabel: 'list detail page');

  void _close() => widget.onClose();

  void _register({required bool open}) {
    CsListDetail._open.remove(_close);
    if (open) CsListDetail._open.add(_close);
  }

  @override
  void didUpdateWidget(CsListDetail old) {
    super.didUpdateWidget(old);
    if (old.detail?.key != widget.detail?.key) {
      _pageKey = GlobalKey(debugLabel: 'list detail page');
    }
  }

  @override
  void dispose() {
    CsListDetail._open.remove(_close);
    super.dispose();
  }

  /// The page, kept by [_pageKey]: its pictures fly into pushed routes from
  /// the list, not here.
  Widget _page(Widget detail) => HeroMode(
    enabled: false,
    child: CsPane(
      close: widget.onClose,
      child: KeyedSubtree(key: _pageKey, child: detail),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final two = CsListDetail.twoPanes(context);
    final detail = widget.detail;
    // Esc closes it only while it shows (not under another tab).
    _register(open: detail != null && TickerMode.valuesOf(context).enabled);
    if (!two) return detail == null ? widget.list : _page(detail);
    final t = context.cs;
    final bigText = CsListDetail._bigText(context);
    return LayoutBuilder(
      builder: (context, box) {
        final listWidth = CsListDetail.listWidth(
          box.maxWidth,
          bigText: bigText,
        );
        return Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              width: listWidth,
              child: CsLayout.area(
                context,
                BoxConstraints.tightFor(width: listWidth),
                // Its buttons stay over it: the Duo's strip has the page's.
                SideStripScope(active: false, child: widget.list),
                removeEnd: true,
              ),
            ),
            VerticalDivider(width: 1, thickness: 1, color: t.colors.line),
            Expanded(
              child: LayoutBuilder(
                builder: (context, pane) => CsLayout.area(
                  context,
                  pane,
                  removeStart: true,
                  AnimatedSwitcher(
                    duration: CsMotion.of(context, CsMotion.fast),
                    child: detail == null
                        ? widget.empty
                        : KeyedSubtree(
                            key: ValueKey(_pageKey),
                            child: _page(detail),
                          ),
                  ),
                ),
              ),
            ),
          ],
        );
      },
    );
  }
}

/// Around the page beside a list ([CsListDetail]).
class CsPane extends InheritedWidget {
  const CsPane({required this.close, required super.child, super.key});

  /// Clears the selection, with what the page would have popped with.
  final void Function([Object? result]) close;

  static CsPane? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<CsPane>();

  @override
  bool updateShouldNotify(CsPane old) => false;
}

/// Closes the page [context] is in: beside a list, its pane's selection
/// ([CsPane]); otherwise its route, popped with [result].
void closePage<T extends Object?>(BuildContext context, [T? result]) {
  final pane = CsPane.maybeOf(context);
  if (pane != null) {
    pane.close(result);
  } else {
    context.pop(result);
  }
}
