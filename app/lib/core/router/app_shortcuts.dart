import 'package:camstead/core/design/cs_list_detail.dart';
import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// Keys that work on every page, with any keyboard (ADR 0108; tablets
/// have keyboards too):
/// - ⌘ or Ctrl with 1, 2, 3: Cameras, History, Settings;
/// - ⌘ or Ctrl with ",": Settings;
/// - Esc: back from the page on top, else close the page beside a list.
///   A sheet, a dialog or a menu closes on Esc by itself first.
///
/// Pages add their own (live view: `LiveKeys`; the clip player:
/// `CsPageKeys`). [go] opens a tab's location (the router's `go`).
class AppShortcuts extends StatelessWidget {
  const AppShortcuts({required this.go, required this.child, super.key});

  final void Function(String location) go;
  final Widget child;

  static const List<String> tabs = [
    AppRoutes.cameras,
    AppRoutes.history,
    AppRoutes.settings,
  ];

  static const List<LogicalKeyboardKey> _digits = [
    LogicalKeyboardKey.digit1,
    LogicalKeyboardKey.digit2,
    LogicalKeyboardKey.digit3,
  ];

  /// Every shortcut, with ⌘ and with Ctrl.
  static Map<ShortcutActivator, Intent> get shortcuts => {
    for (final meta in [false, true]) ...{
      for (final (i, key) in _digits.indexed)
        SingleActivator(key, control: !meta, meta: meta): TabIntent(i),
      SingleActivator(LogicalKeyboardKey.comma, control: !meta, meta: meta):
          const TabIntent(2),
    },
    const SingleActivator(LogicalKeyboardKey.escape): const BackIntent(),
  };

  @override
  Widget build(BuildContext context) => Shortcuts(
    shortcuts: shortcuts,
    child: Actions(
      actions: {
        TabIntent: CallbackAction<TabIntent>(
          onInvoke: (i) {
            go(tabs[i.index]);
            return null;
          },
        ),
        BackIntent: BackAction(),
      },
      child: child,
    ),
  );
}

/// Opens the tab at [index].
class TabIntent extends Intent {
  const TabIntent(this.index);
  final int index;
}

/// Esc on a page: back, or close the page beside a list.
class BackIntent extends Intent {
  const BackIntent();
}

/// [BackIntent]: pops the page on top of the root navigator (its PopScope
/// still decides), else closes the page beside a list on screen. Disabled
/// over a sheet, a dialog or a menu, so Esc goes on to their own
/// dismissal.
class BackAction extends Action<BackIntent> {
  NavigatorState? get _root => rootNavigatorKey.currentState;

  bool get _overPopup {
    final focused = FocusManager.instance.primaryFocus?.context;
    if (focused == null) return false;
    return ModalRoute.of(focused) is PopupRoute;
  }

  @override
  bool isEnabled(BackIntent intent) {
    if (_overPopup) return false;
    return (_root?.canPop() ?? false) || CsListDetail.hasOpenPane;
  }

  @override
  Object? invoke(BackIntent intent) {
    final root = _root;
    if (root != null && root.canPop()) {
      root.maybePop();
    } else {
      CsListDetail.closeTopPane();
    }
    return null;
  }
}
