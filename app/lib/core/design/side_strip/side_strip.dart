import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:camstead/core/design/cs_button.dart';
import 'package:camstead/core/design/design.dart' show SideStripButtons;
import 'package:camstead/core/design/side_strip/cs_app_bar.dart'
    show SideStripButtons;
import 'package:camstead/core/design/side_strip/side_strip_symbols.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';

/// The iPhone Duo's strip beside its camera, which holds the status bar and
/// the app's navigation and page actions as iOS's own buttons
/// (ios/Runner/SideStrip.swift; ADR 0122; app/agent-notes/layout.md "The
/// iPhone Duo").
///
/// iOS says which side the strip is on, or that there is none (every other
/// device, and the Duo open and upright). While there is one:
///
/// * [SideStripFrame] lays the whole app out beside it;
/// * [SideStripButtons] (so every `CsAppBar`) keeps its title and gives its
///   icon buttons to the strip;
/// * `CsTabsScaffold` gives it the tabs.
///
/// What the strip shows is read once per frame from what is on screen (the
/// top page's bar, the tabs) and sent to iOS when it changed.
///
/// iOS's buttons lie over the app, so nothing the app draws can cover them
/// by itself. Two rules keep them to what a finger could press:
///
/// * under a [SideStripCover] (App lock) only what is inside the top one is
///   in the strip;
/// * whatever else lies over the page, known here or not, blocks them: the
///   page must be reachable by a tap (`_reaches`), looked at every frame and
///   again when a button, a tab or a menu's row is picked.
///
/// A page's background that isn't one colour goes on under the strip
/// ([SideStripWash]), so the two read as one surface. A video on the full
/// screen ([SideStripImmersive]) has the strip's room too, and nothing is in
/// it.
enum SideStripEdge { left, right }

class SideStrip extends ChangeNotifier {
  SideStrip({MethodChannel? channel}) : _channel = channel ?? _appChannel;

  static const _appChannel = MethodChannel('camstead/side_strip');

  static SideStrip instance = SideStrip();

  final MethodChannel _channel;

  /// Whether this is a Duo held open (its hinge, not its size: half of the
  /// open screen is as narrow as a phone). iOS turns the open screen as it
  /// is held, so nothing locks its orientation.
  bool get unfolded => _unfolded;
  bool _unfolded = false;

  void _setUnfolded(Object? value) {
    final now = value == true;
    if (now == _unfolded) return;
    _unfolded = now;
    notifyListeners();
  }

  @visibleForTesting
  void debugSetUnfolded({required bool unfolded}) => _setUnfolded(unfolded);

  final _immersives = <Object>{};

  /// A video has the whole display ([SideStripImmersive]): no strip.
  bool get immersive => _immersives.isNotEmpty;

  void _immerse(Object owner, {required bool on}) {
    if (!(on ? _immersives.add(owner) : _immersives.remove(owner))) return;
    // Called while the tree is built or taken down: told right after.
    scheduleMicrotask(() {
      notifyListeners();
      WidgetsBinding.instance.scheduleFrame();
    });
  }

  /// Where iOS puts the strip; null where there is none.
  SideStripEdge? get edge => _edge;
  SideStripEdge? _edge;

  final _bars = <SideStripBarSource>[];
  final _tabs = <SideStripTabsSource>[];
  final _covers = <_SideStripCoverState>[];
  final _navigators = <NavigatorState, List<Route<dynamic>>>{};

  final _washes = <_SideStripWashState>[];

  bool _started = false;
  bool _following = false;

  /// Asks iOS where the strip is and follows it. Only the iPhone app can
  /// have one; anywhere else this does nothing.
  Future<void> start() async {
    if (_started || !PlatformCaps.current.isIOS) return;
    _started = true;
    _channel.setMethodCallHandler(_onCall);
    try {
      _setEdge(await _channel.invokeMethod<String>('edge'));
      _setUnfolded(await _channel.invokeMethod<bool>('unfolded'));
    } on MissingPluginException {
      // An engine without the app's own window (a background launch).
    } on PlatformException catch (e) {
      debugPrint('SideStrip: $e');
    }
  }

  void _setEdge(String? name) {
    final now = switch (name) {
      'left' => SideStripEdge.left,
      'right' => SideStripEdge.right,
      _ => null,
    };
    if (now == _edge) return;
    _edge = now;
    _sent = null;
    if (now != null && !_following) {
      _following = true;
      WidgetsBinding.instance.addPersistentFrameCallback((_) => _sync());
    }
    notifyListeners();
    WidgetsBinding.instance.scheduleFrame();
  }

  /// As iOS would: a test's way to put the strip on a side or take it away.
  @visibleForTesting
  void debugSetEdge(SideStripEdge? edge) => _setEdge(edge?.name);

  /// What a tap on the button called [id] does, for tests.
  @visibleForTesting
  void debugTap(String id) => _tap(id);

  /// The channel to iOS, for tests to hear what it is told.
  @visibleForTesting
  static MethodChannel get debugChannel => _appChannel;

  @visibleForTesting
  Future<Object?> debugCall(MethodCall call) => _onCall(call);

  /// What iOS was last told to show.
  @visibleForTesting
  Map<String, Object?>? get debugShown => _sent;

  Future<Object?> _onCall(MethodCall call) async {
    switch (call.method) {
      case 'edge':
        _setEdge(call.arguments as String?);
      case 'unfolded':
        _setUnfolded(call.arguments);
      case 'tap':
        _tap(call.arguments as String);
      case 'tab':
        _selectTab(call.arguments as String);
      case 'menu':
        return await _openMenu(call.arguments as String);
      case 'pick':
        final args = call.arguments as Map;
        _pick(args['opening'] as int, args['index'] as int);
    }
    return null;
  }

  static int _serials = 0;

  /// A number for one page's bar, or the tabs: what iOS is told of carries
  /// it, so that what comes back late can't be taken for another page's.
  static int newSerial() => ++_serials;

  // ─── What is on screen ──────────────────────────────────────────────────

  void addBar(SideStripBarSource bar) => _bars.add(bar);
  void removeBar(SideStripBarSource bar) => _bars.remove(bar);
  void addTabs(SideStripTabsSource tabs) => _tabs.add(tabs);
  void removeTabs(SideStripTabsSource tabs) => _tabs.remove(tabs);

  void _addCover(_SideStripCoverState cover) => _covers.add(cover);
  void _removeCover(_SideStripCoverState cover) => _covers.remove(cover);

  /// The cover drawn over the others, by where they are in the tree: the
  /// order they came in says nothing (a call ringing while the app is
  /// locked comes last and is under the lock).
  _SideStripCoverState? get _topCover {
    final up = _covers.where((c) => c.mounted);
    if (up.length < 2) return up.firstOrNull;
    return up.reduce((a, b) => _drawnAfter(a.context, b.context) ? a : b);
  }

  static bool _drawnAfter(BuildContext a, BuildContext b) {
    List<Element> path(BuildContext context) {
      final path = [context as Element];
      context.visitAncestorElements((at) {
        path.add(at);
        return true;
      });
      return path.reversed.toList();
    }

    final (one, other) = (path(a), path(b));
    var at = 0;
    while (at < one.length && at < other.length && one[at] == other[at]) {
      at++;
    }
    // One inside the other: the inner one is drawn over it.
    if (at == one.length || at == other.length) {
      return one.length > other.length;
    }
    var after = false;
    one[at - 1].visitChildren((child) {
      if (child == one[at]) after = true;
      if (child == other[at]) after = false;
    });
    return after;
  }

  static bool _within(BuildContext context, _SideStripCoverState? cover) {
    if (cover == null) return true;
    var found = false;
    context.visitAncestorElements((at) {
      found = at == cover.context;
      return !found;
    });
    return found;
  }

  /// Whether the page of [context] is the one on screen on its navigator
  /// and on every navigator around it; not when a tab nobody is looking at
  /// holds it. Dialogs and sheets over it don't count as pages.
  bool _isTopPage(BuildContext context) {
    // Looked at, not depended on: a navigator asked about must not build its
    // pages again for it.
    if (!TickerMode.getValuesNotifier(context).value.enabled) return false;
    BuildContext? at = context;
    while (at != null) {
      final route = ModalRoute.of(at);
      if (route == null) return true;
      final navigator = route.navigator;
      if (navigator == null) return false;
      final routes = _navigators[navigator];
      if (routes != null) {
        final top = routes.reversed.where((r) => r is! PopupRoute).firstOrNull;
        if (top != null && top != route) return false;
      } else if (!route.isCurrent) {
        // A navigator without a [SideStripObserver]: nothing says whether
        // a dialog or a page is over this one.
        return false;
      }
      at = navigator.mounted ? navigator.context : null;
    }
    return true;
  }

  bool _onScreen(BuildContext context, _SideStripCoverState? cover) =>
      context.mounted && _within(context, cover) && _isTopPage(context);

  SideStripTabsSource? get _currentTabs {
    final cover = _topCover;
    return _tabs.reversed.where((t) => _onScreen(t.context, cover)).firstOrNull;
  }

  SideStripBarSource? get _currentBar {
    final cover = _topCover;
    return _bars.reversed.where((b) => _onScreen(b.context, cover)).firstOrNull;
  }

  /// Whether a tap somewhere on the page of [context] gets to it: no dialog,
  /// sheet, menu, overlay or layer of any kind lies all over it.
  static bool _reaches(BuildContext context) {
    final page = (ModalRoute.of(context)?.subtreeContext ?? context)
        .findRenderObject();
    if (page is! RenderBox || !page.attached || !page.hasSize) return false;
    final view = View.of(context);
    final area = MatrixUtils.transformRect(
      page.getTransformTo(null),
      Offset.zero & page.size,
    ).intersect(Offset.zero & view.physicalSize / view.devicePixelRatio);
    if (area.width < 1 || area.height < 1) return false;
    // Nearly always the first one; a flash at the top covers a few.
    for (final y in const [0.05, 0.5, 0.9, 0.3, 0.7]) {
      for (final x in const [0.5, 0.1, 0.9]) {
        final result = HitTestResult();
        RendererBinding.instance.hitTestInView(
          result,
          area.topLeft + Offset(area.width * x, area.height * y),
          view.viewId,
        );
        if (result.path.any((entry) => entry.target == page)) return true;
      }
    }
    return false;
  }

  /// Whether the page of [context] is sliding or fading in, or following a
  /// finger back. It can't be pressed on the way ([_reaches] says so if it
  /// is asked), but its buttons don't flicker.
  static bool _moving(BuildContext context) {
    final route = ModalRoute.of(context);
    if (route == null) return false;
    final animation = route.animation;
    // Offstage: its first frame, measured before it is shown (Hero).
    return route.offstage ||
        (animation != null && !animation.isCompleted) ||
        (route.navigator?.userGestureInProgress ?? false);
  }

  /// The colour of the page on screen, for the strip beside it.
  Color? get pageColor => _pageColor;
  Color? _pageColor;

  /// A dialog or a sheet is up: the strip darkens with the app.
  bool get dimmed => _dimmed;
  bool _dimmed = false;

  /// The page on screen's own background, where it has one, and its height.
  _SideStripWashState? _wash;
  double _washHeight = 0;

  void _washChanged(_SideStripWashState wash) {
    // Called while the page is built: the strip follows right after.
    if (wash == _wash) scheduleMicrotask(notifyListeners);
  }

  /// Whether a dialog, a sheet or a menu is up where it can be seen. One left
  /// open in the pane is not while another tab or a page over the app has the
  /// screen: the strip is then that page's, and its Back is the only one.
  bool _popupUp(_SideStripCoverState? cover) {
    for (final MapEntry(key: navigator, value: routes) in _navigators.entries) {
      final last = routes.lastOrNull;
      if (last is PopupRoute &&
          last.isActive &&
          navigator.mounted &&
          _onScreen(navigator.context, cover)) {
        return true;
      }
    }
    return false;
  }

  // ─── Once per frame ─────────────────────────────────────────────────────

  Map<String, Object?>? _sent;
  final _buttons = <String, VoidCallback?>{};
  final _menus = <String, SideStripAction>{};

  /// Whose [_buttons] and [_menus] are.
  SideStripBarSource? _buttonsOf;

  void _sync() {
    if (_edge == null) return;
    if (immersive) {
      _buttons.clear();
      _menus.clear();
      _buttonsOf = null;
      _menu = null;
      const none = <String, Object?>{'hidden': true};
      if (_same(none, _sent)) return;
      _sent = none;
      _tell('update', none);
      return;
    }
    final cover = _topCover;
    final bar = _currentBar;
    final tabs = _currentTabs;
    final page = bar?.context ?? tabs?.context;
    final dimmed = _popupUp(cover) || (cover?.widget.overScrim ?? false);
    final blocked =
        dimmed || (page != null && !_moving(page) && !_reaches(page));
    final theme = _themeOf(page ?? cover?.context);

    _buttons.clear();
    _menus.clear();
    // Every page's own: another page's button or menu of the same name
    // (every page has a "back") is never this one.
    String name(SideStripAction action) => '${bar!.serial}/${action.id}';
    final leading = bar?.readLeading();
    final actions = bar?.readActions() ?? const <SideStripAction>[];
    for (final action in [?leading, ...actions]) {
      if (action.menu != null) {
        _menus[name(action)] = action;
      } else {
        _buttons[name(action)] = action.onPressed;
      }
    }
    _buttonsOf = bar;
    final state = <String, Object?>{
      'tabs': tabs == null
          ? null
          : {
              'selected': tabs.selected,
              'items': [
                for (final (index, tab) in tabs.readTabs().indexed)
                  {
                    'id': '${tabs.serial}/$index',
                    'title': tab.title,
                    ..._drawing(tab.icon),
                    'badge': tab.badge,
                  },
              ],
            },
      'leading': leading?.describe(this, name(leading)),
      'actions': [for (final a in actions) a.describe(this, name(a))],
      'blocked': blocked,
      'dark': theme?.brightness == Brightness.dark,
      if (theme != null) ...{
        'tint': theme.colorScheme.primary.toARGB32(),
        'ink': theme.colorScheme.onSurface.toARGB32(),
      },
    };
    if (!_same(state, _sent)) {
      _sent = state;
      _tell('update', state);
    }
    // After the update: a menu whose page is gone, or that something came
    // over, must not be there to pick from.
    if (_menu case final menu? when blocked || !_menus.containsKey(menu.id)) {
      _menu = null;
      _tell('closeMenu');
    }
    // App lock has no bar to ask.
    final color = cover != null && page == null && !cover.widget.overScrim
        ? theme?.scaffoldBackgroundColor
        : (bar?.color ?? theme?.scaffoldBackgroundColor);
    final wash = _washes.reversed
        .where((w) => _onScreen(w.context, cover))
        .firstOrNull;
    final washHeight = wash?.context.size?.height ?? 0;
    if (color != _pageColor ||
        dimmed != _dimmed ||
        wash != _wash ||
        washHeight != _washHeight) {
      _pageColor = color;
      _dimmed = dimmed;
      _wash = wash;
      _washHeight = washHeight;
      // This runs after the frame was built: the strip follows in the next.
      scheduleMicrotask(notifyListeners);
    }
  }

  void _tell(String method, [Object? arguments]) => unawaited(
    _channel.invokeMethod<void>(method, arguments).catchError((Object e) {
      debugPrint('SideStrip: $e');
    }, test: (e) => e is MissingPluginException || e is PlatformException),
  );

  /// Two sent states, or parts of them.
  static bool _same(Object? a, Object? b) => switch ((a, b)) {
    (final Uint8List a, final Uint8List b) => identical(a, b),
    (final List<Object?> a, final List<Object?> b) =>
      a.length == b.length &&
          [for (var i = 0; i < a.length; i++) i]
              .every((i) => _same(a[i], b[i])),
    (final Map<Object?, Object?> a, final Map<Object?, Object?> b) =>
      a.length == b.length &&
          a.keys.every((k) => b.containsKey(k) && _same(a[k], b[k])),
    _ => a == b,
  };

  ThemeData? _themeOf(BuildContext? context) =>
      context == null || !context.mounted ? null : Theme.of(context);

  /// Whether what iOS shows is still what a finger could press: asked when
  /// something is picked, which can be before the next frame was read.
  bool get _live {
    final bar = _currentBar;
    return bar != null && bar == _buttonsOf && _reaches(bar.context);
  }

  void _tap(String id) {
    if (_live) _buttons[id]?.call();
  }

  void _selectTab(String id) {
    // iOS has lit the tab already: whatever comes of it, it is told again
    // which one is on screen.
    _sent = null;
    WidgetsBinding.instance.scheduleFrame();
    final tabs = _currentTabs;
    if (tabs == null || !_reaches(tabs.context)) return;
    final [serial, index] = id.split('/');
    if (serial == '${tabs.serial}') tabs.onSelected(int.parse(index));
  }

  // ─── Menus ──────────────────────────────────────────────────────────────

  /// The menu iOS last opened: its rows are good for that one opening.
  ({int opening, String id, List<PopupMenuEntry<Object?>> entries})? _menu;
  int _openings = 0;

  /// The rows of the menu called [id], built as the app builds them (where
  /// nobody sees) and read.
  Future<Map<String, Object?>?> _openMenu(String id) async {
    _menu = null;
    final action = _menus[id];
    final menu = action?.menu;
    if (action == null || menu == null || !action.element.mounted || !_live) {
      return null;
    }
    final opening = ++_openings;
    menu.opened?.call();
    final entries = menu.entries(action.element);
    _menu = (opening: opening, id: id, entries: entries);
    final read = await action.host.readRows(entries);
    // The page changed, or it was opened again, while they were read.
    if (_menu?.opening != opening) return null;
    return {
      'opening': opening,
      'rows': [
        for (final (index, row) in read.indexed)
          if (row != null && row.title.isNotEmpty)
            {
              'index': index,
              'title': row.title,
              if (row.subtitle != null) 'subtitle': row.subtitle,
              ..._drawing(row.icon),
              'checked': row.checked,
              'destructive': row.destructive,
              'enabled': switch (entries[index]) {
                final PopupMenuItem<Object?> item => item.enabled,
                _ => false,
              },
            },
      ],
    };
  }

  void _pick(int opening, int index) {
    final menu = _menu;
    if (menu == null || menu.opening != opening) return;
    _menu = null;
    final action = _menus[menu.id];
    if (action == null || !_live) return;
    final entry = menu.entries.elementAtOrNull(index);
    if (entry is! PopupMenuItem<Object?> || !entry.enabled) return;
    entry.onTap?.call();
    final value = entry.value;
    if (value != null) action.menu?.selected(value);
  }

  // ─── Icons ──────────────────────────────────────────────────────────────

  final _pictures = <IconData, Uint8List?>{};

  /// [icon] as iOS draws it, or a picture of ours while iOS has none.
  Map<String, Object?> _drawing(IconData? icon) {
    if (icon == null) return const {};
    if (sideStripSymbols[icon] case final symbol?) return {'symbol': symbol};
    if (!_pictures.containsKey(icon)) {
      _pictures[icon] = null;
      unawaited(
        _paint(icon).then((picture) {
          _pictures[icon] = picture;
          WidgetsBinding.instance.scheduleFrame();
        }),
      );
    }
    final picture = _pictures[icon];
    return {'symbol': null, 'picture': ?picture};
  }

  static Future<Uint8List?> _paint(IconData icon) async {
    const size = 24.0;
    const scale = 3.0;
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder)..scale(scale);
    TextPainter(
        textDirection: TextDirection.ltr,
        text: TextSpan(
          text: String.fromCharCode(icon.codePoint),
          style: TextStyle(
            inherit: false,
            fontSize: size,
            color: Colors.black,
            fontFamily: icon.fontFamily,
            package: icon.fontPackage,
          ),
        ),
      )
      ..layout()
      ..paint(canvas, Offset.zero)
      ..dispose();
    final image = await recorder.endRecording().toImage(
      (size * scale).round(),
      (size * scale).round(),
    );
    final data = await image.toByteData(format: ui.ImageByteFormat.png);
    image.dispose();
    return data?.buffer.asUint8List();
  }

  @visibleForTesting
  void debugReset() {
    _edge = null;
    _sent = null;
    _pageColor = null;
    _dimmed = false;
    _wash = null;
    _washHeight = 0;
    _washes.clear();
    _covers.clear();
    _navigators.clear();
    _buttonsOf = null;
    _menu = null;
    _unfolded = false;
    _immersives.clear();
  }
}

/// Follows one navigator's pages, for the strip to know whose bar is on
/// screen. Each navigator needs its own.
class SideStripObserver extends NavigatorObserver {
  List<Route<dynamic>> get _routes =>
      SideStrip.instance._navigators.putIfAbsent(navigator!, () => []);

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) {
    _forgetGone();
    // go_router tells the root's observers of the tabs' pages too.
    if (route.navigator != navigator) return;
    _routes.add(route);
  }

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _routes.remove(route);

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _routes.remove(route);

  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) {
    if (newRoute != null && newRoute.navigator != navigator) return;
    final routes = _routes;
    final at = oldRoute == null ? -1 : routes.indexOf(oldRoute);
    if (at >= 0) routes.removeAt(at);
    if (newRoute != null) routes.insert(at < 0 ? routes.length : at, newRoute);
  }

  static void _forgetGone() => SideStrip.instance._navigators.removeWhere(
    (navigator, _) => !navigator.mounted,
  );
}

/// The page on screen's bar.
abstract interface class SideStripBarSource {
  /// No other bar's, ever ([SideStrip.newSerial]).
  int get serial;
  BuildContext get context;
  Color? get color;
  SideStripAction? readLeading();
  List<SideStripAction> readActions();
}

/// The app's tabs.
abstract interface class SideStripTabsSource {
  /// As [SideStripBarSource.serial].
  int get serial;
  BuildContext get context;
  int get selected;
  ValueChanged<int> get onSelected;
  List<SideStripTab> readTabs();
}

/// A tab, read: its name, its icon and the count or dot on it.
typedef SideStripTab = ({String title, IconData? icon, String? badge});

/// Where an action is built, unseen, and where its menu's rows can be too.
abstract interface class SideStripActionHost {
  Future<List<SideStripRow?>> readRows(List<PopupMenuEntry<Object?>> entries);
}

/// A menu behind an action.
class SideStripMenu {
  const SideStripMenu({
    required this.entries,
    required this.selected,
    this.opened,
  });

  final List<PopupMenuEntry<Object?>> Function(BuildContext context) entries;
  final void Function(Object value) selected;
  final VoidCallback? opened;
}

/// An icon button of the page's bar, as the strip shows it.
class SideStripAction {
  const SideStripAction({
    required this.id,
    required this.title,
    required this.icon,
    required this.host,
    required this.element,
    this.badge,
    this.onPressed,
    this.menu,
    this.prominent = false,
  });

  final String id;
  final String title;
  final IconData icon;

  /// null: none; empty: a dot; else its words.
  final String? badge;
  final VoidCallback? onPressed;
  final SideStripMenu? menu;

  /// In the theme's color.
  final bool prominent;
  final SideStripActionHost host;
  final BuildContext element;

  Map<String, Object?> describe(SideStrip strip, String name) => {
    'id': name,
    'title': title,
    ...strip._drawing(icon),
    'enabled': menu != null || onPressed != null,
    'badge': badge,
    'menu': menu != null,
    'prominent': prominent,
  };
}

/// A row of a menu, read.
typedef SideStripRow = ({
  String title,
  String? subtitle,
  IconData? icon,
  bool checked,
  bool destructive,
});

/// Reads buttons, icons and words off what the app built.
abstract final class SideStripReader {
  /// The icon buttons and menus under [root], in order; null when it holds
  /// anything else a person sees or presses (words, a spinner, a switch, a
  /// picture with a tap on it), known here or not: it then stays in the bar
  /// as it is, rather than be missing from both.
  static List<(Element, String?)>? buttons(Element root) {
    final found = <(Element, String?)>[];
    var other = false;
    void visit(Element element, {String? badge, bool inTooltip = false}) {
      if (other) return;
      final widget = element.widget;
      if (_marked(widget) case final child?) {
        // Around the button: its words are the count, not the button's.
        final count = SideStripReader.badge(element) ?? badge;
        _child(element, child, (inner) => visit(inner, badge: count));
        return;
      }
      if (widget is IconButton ||
          widget is CsCircleButton ||
          widget is PopupMenuButton) {
        if (icon(element) == null || _hasMore(element)) {
          other = true;
        } else {
          found.add((element, SideStripReader.badge(element) ?? badge));
        }
        return;
      }
      if (widget is GestureDetector ||
          widget is RawGestureDetector ||
          widget is InkResponse ||
          widget is Draggable ||
          // A tooltip's own only watches for a long press.
          widget is Listener && !inTooltip) {
        other = true;
        return;
      }
      var children = 0;
      element.visitChildren((child) {
        children++;
        visit(
          child,
          badge: badge,
          inTooltip: widget is RawTooltip || inTooltip && widget is! Listener,
        );
      });
      // The end of a branch that isn't a button: room between two
      // (SizedBox) or nothing, unless it draws.
      if (children == 0 && widget is RenderObjectWidget && !_isRoom(widget)) {
        final box = element.renderObject;
        other |= box is! RenderBox || !box.hasSize || !box.size.isEmpty;
      }
    }

    visit(root);
    return other ? null : found;
  }

  static bool _isRoom(Widget widget) =>
      widget is ConstrainedBox ||
      widget is SizedBox ||
      widget is LimitedBox ||
      widget is Padding ||
      widget is Align;

  /// What is under a count or a dot of the app's, when [widget] is one.
  static Widget? _marked(Widget widget) => switch (widget) {
    Badge(isLabelVisible: true, :final child) => child,
    _ => null,
  };

  static void _child(
    Element element,
    Widget child,
    void Function(Element element) visit,
  ) {
    void inside(Element inner) => identical(inner.widget, child)
        ? visit(inner)
        : inner.visitChildren(inside);
    element.visitChildren(inside);
  }

  /// Whether a button shows words or a spinner besides its icon.
  static bool _hasMore(Element button) {
    var more = false;
    void visit(Element element) {
      if (more) return;
      final widget = element.widget;
      if (_marked(widget) case final child?) {
        _child(element, child, visit);
        return;
      }
      if (widget is Icon) return;
      if (widget is RichText || widget is ProgressIndicator) {
        more = true;
        return;
      }
      element.visitChildren(visit);
    }

    visit(button);
    return more;
  }

  static IconData? icon(Element root) {
    IconData? found;
    void visit(Element element) {
      if (found != null) return;
      if (element.widget case final Icon icon) {
        found = icon.icon;
        return;
      }
      element.visitChildren(visit);
    }

    visit(root);
    return found;
  }

  /// The dot or count over an icon: null none, empty a dot.
  static String? badge(Element root) {
    String? found;
    void visit(Element element) {
      if (found != null) return;
      switch (element.widget) {
        case Badge(isLabelVisible: true, :final label):
          found = label is Text ? label.data ?? '' : '';
          return;
      }
      element.visitChildren(visit);
    }

    visit(root);
    return found;
  }

  static SideStripRow row(Element root) {
    final words = <String>[];
    IconData? icon;
    var checked = false;
    var destructive = false;
    final error = Theme.of(root).colorScheme.error;
    void visit(Element element) {
      switch (element.widget) {
        case Badge():
          // Its count isn't the row's name; its child may be.
          break;
        case Icon(icon: Icons.check):
          checked = true;
          return;
        case Icon(icon: final data):
          icon ??= data;
          return;
        case Text(:final data, :final textSpan):
          final text = data ?? textSpan?.toPlainText();
          if (text != null && text.trim().isNotEmpty) {
            // The app writes what can't be undone in the theme's red.
            if (words.isEmpty) destructive = _inkOf(element) == error;
            words.add(text.trim());
          }
          return;
        case CheckedPopupMenuItem(checked: true):
          checked = true;
      }
      element.visitChildren(visit);
    }

    visit(root);
    return (
      title: words.firstOrNull ?? '',
      subtitle: words.elementAtOrNull(1),
      icon: icon,
      checked: checked,
      destructive: destructive,
    );
  }

  /// The colour a [Text] came out in, whoever gave it.
  static Color? _inkOf(Element text) {
    Color? ink;
    void visit(Element element) {
      if (element.widget case RichText(:final text)) {
        ink ??= text.style?.color;
        return;
      }
      element.visitChildren(visit);
    }

    visit(text);
    return ink;
  }
}

/// Whether the strip takes the bars and tabs built under here, and how wide
/// it is.
class SideStripScope extends InheritedWidget {
  const SideStripScope({
    required this.active,
    required super.child,
    this.room = EdgeInsets.zero,
    this.inCase = false,
    super.key,
  });

  final bool active;

  /// The strip's width, on its side of the page.
  final EdgeInsets room;

  /// A case comes over the screen's left edge (iOS's "Shift Left Edge").
  final bool inCase;

  /// Whether a bar at [context] gives its buttons to the strip: there is
  /// one, and [context] is a page beside it (not a list beside its open page,
  /// whose buttons stay over the list, nor a sheet).
  static bool isActive(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<SideStripScope>()?.active ??
      false;

  /// The left margin of what stands [margin] from the screen's edge, nearer
  /// than a page's own [CsSpace.screen]: that much when a case comes over
  /// the edge ([inCase]), else [margin]. For text, buttons and frames; a
  /// background or a full-screen video goes on under the case.
  static double leftMargin(BuildContext context, double margin) {
    final scope = context.dependOnInheritedWidgetOfExactType<SideStripScope>();
    return scope?.inCase ?? false ? math.max(margin, CsSpace.screen) : margin;
  }

  @override
  bool updateShouldNotify(SideStripScope oldWidget) =>
      active != oldWidget.active ||
      room != oldWidget.room ||
      inCase != oldWidget.inCase;
}

/// [child] (the whole app) beside the strip: no page, sheet or dialog of
/// ours is drawn under the camera, the clock or the buttons. Without a strip
/// it is [child] as it was, at the same place in the tree, so opening or
/// closing the phone rebuilds nothing.
class SideStripFrame extends StatefulWidget {
  const SideStripFrame({required this.child, super.key});

  final Widget child;

  @override
  State<SideStripFrame> createState() => _SideStripFrameState();
}

class _SideStripFrameState extends State<SideStripFrame> {
  final SideStrip _strip = SideStrip.instance;

  @override
  void initState() {
    super.initState();
    unawaited(_strip.start());
  }

  /// Narrower than this is a rounded corner or a notch, not the strip: iOS
  /// names the side a moment before it moves the safe area there.
  static const _narrowest = 40.0;

  /// iOS's "Shift Left Edge" (a case over the closed Duo's left edge) makes
  /// the screen 461 points wide instead of 466, both 678 high, and says
  /// nothing else (ADR 0122). By shape, so that a larger Display Zoom reads
  /// the same.
  static const double _shiftedShape = 463.5 / 678;

  /// Only upright: on its side it hasn't been measured.
  bool _shifted(Size screen, double strip) =>
      _strip.edge == SideStripEdge.right &&
      strip >= _narrowest &&
      !_strip.unfolded &&
      screen.width < screen.height * _shiftedShape;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _strip,
    child: widget.child,
    builder: (context, child) {
      final media = MediaQuery.of(context);
      final inset = switch (_strip.edge) {
        SideStripEdge.left => media.padding.left,
        SideStripEdge.right => media.padding.right,
        null => 0.0,
      };
      final active = inset >= _narrowest && !_strip.immersive;
      final width = active ? inset : 0.0;
      final left = _strip.edge == SideStripEdge.left;
      EdgeInsets without(EdgeInsets insets) => !active
          ? insets
          : left
          ? insets.copyWith(left: math.max(0, insets.left - width))
          : insets.copyWith(right: math.max(0, insets.right - width));
      return Stack(
        children: [
          Positioned.fill(
            left: left ? width : 0,
            right: left ? 0 : width,
            child: MediaQuery(
              data: media.copyWith(
                size: Size(media.size.width - width, media.size.height),
                padding: without(media.padding),
                viewPadding: without(media.viewPadding),
                systemGestureInsets: without(media.systemGestureInsets),
              ),
              child: SideStripScope(
                active: active,
                inCase: _shifted(media.size, inset),
                room: EdgeInsets.only(
                  left: left ? width : 0,
                  right: left ? 0 : width,
                ),
                child: child!,
              ),
            ),
          ),
          // Over the app: a list that scrolls out of its page (live view's
          // events) ends here.
          Positioned(
            top: 0,
            bottom: 0,
            left: left ? 0 : null,
            right: left ? null : 0,
            width: width,
            child: _Strip(strip: _strip, left: left),
          ),
        ],
      );
    },
  );
}

/// The strip's own surface: the page's colour and background
/// ([SideStripWash]), darkened with the app while a dialog or a sheet is up.
class _Strip extends StatelessWidget {
  const _Strip({required this.strip, required this.left});

  final SideStrip strip;
  final bool left;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final duration = CsMotion.of(context, CsMotion.base);
    final wash = strip._wash;
    return ClipRect(
      child: Stack(
        fit: StackFit.expand,
        children: [
          AnimatedContainer(
            key: const ValueKey('side-strip'),
            duration: duration,
            curve: CsMotion.baseCurve,
            color: strip.pageColor ?? theme.scaffoldBackgroundColor,
          ),
          IgnorePointer(
            child: AnimatedSwitcher(
              duration: duration,
              child: wash == null || !wash.mounted
                  ? const SizedBox.expand()
                  : _WashEnd(
                      key: ObjectKey(wash),
                      wash: wash,
                      height: strip._washHeight,
                      left: left,
                    ),
            ),
          ),
          IgnorePointer(
            child: AnimatedOpacity(
              opacity: strip.dimmed ? 1 : 0,
              duration: duration,
              curve: CsMotion.baseCurve,
              child: ColoredBox(
                color:
                    theme.bottomSheetTheme.modalBarrierColor ??
                    context.cs.colors.scrim.withValues(alpha: CsOpacity.dimmed),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// A page's background that goes on under the strip: [background] is laid
/// out as wide as the page and the strip together, the page shows its part
/// behind [child] and the strip the rest, moving with it when the page
/// scrolls. It is built twice, so it holds no state or key of its own.
class SideStripWash extends StatefulWidget {
  const SideStripWash({
    required this.background,
    required this.child,
    super.key,
  });

  final Widget background;
  final Widget child;

  @override
  State<SideStripWash> createState() => _SideStripWashState();
}

class _SideStripWashState extends State<SideStripWash> {
  final _link = LayerLink();
  bool _added = false;

  void _follow(bool active) {
    if (active == _added) return;
    _added = active;
    final washes = SideStrip.instance._washes;
    active ? washes.add(this) : washes.remove(this);
  }

  @override
  void didUpdateWidget(SideStripWash old) {
    super.didUpdateWidget(old);
    SideStrip.instance._washChanged(this);
  }

  @override
  void dispose() {
    _follow(false);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = context.dependOnInheritedWidgetOfExactType<SideStripScope>();
    final active = scope?.active ?? false;
    _follow(active);
    final room = active ? scope!.room : EdgeInsets.zero;
    return CompositedTransformTarget(
      link: _link,
      child: Stack(
        fit: StackFit.passthrough,
        children: [
          Positioned(
            top: 0,
            bottom: 0,
            left: -room.left,
            right: -room.right,
            child: widget.background,
          ),
          widget.child,
        ],
      ),
    );
  }
}

/// The strip's part of the page's [SideStripWash].
class _WashEnd extends StatelessWidget {
  const _WashEnd({
    required this.wash,
    required this.height,
    required this.left,
    super.key,
  });

  final _SideStripWashState wash;
  final double height;
  final bool left;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final page = wash._link.leaderSize?.width ?? 0;
      final side = left ? Alignment.topLeft : Alignment.topRight;
      return Align(
        alignment: Alignment.topLeft,
        child: CompositedTransformFollower(
          link: wash._link,
          showWhenUnlinked: false,
          targetAnchor: side,
          followerAnchor: left ? Alignment.topRight : Alignment.topLeft,
          child: ClipRect(
            child: SizedBox(
              width: box.maxWidth,
              height: height,
              child: OverflowBox(
                alignment: side,
                minWidth: page + box.maxWidth,
                maxWidth: page + box.maxWidth,
                child: wash.widget.background,
              ),
            ),
          ),
        ),
      );
    },
  );
}

/// A video on the full screen: while this is in the tree the app has the
/// whole display, the strip's room included, and the strip shows nothing.
/// The safe area still says where the camera is, for the video's buttons.
class SideStripImmersive extends StatefulWidget {
  const SideStripImmersive({required this.child, super.key});

  final Widget child;

  @override
  State<SideStripImmersive> createState() => _SideStripImmersiveState();
}

class _SideStripImmersiveState extends State<SideStripImmersive> {
  @override
  void initState() {
    super.initState();
    SideStrip.instance._immerse(this, on: true);
  }

  @override
  void dispose() {
    SideStrip.instance._immerse(this, on: false);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// Over the whole app while this is in the tree (App lock): the strip has only what is
/// inside [child], so a layer with a bar of its own keeps its buttons
/// there and one without leaves the strip empty.
class SideStripCover extends StatefulWidget {
  const SideStripCover({
    required this.child,
    this.overScrim = false,
    super.key,
  });

  /// Whether the app shows through, darkened, around [child]: the strip
  /// darkens with it.
  final bool overScrim;
  final Widget child;

  @override
  State<SideStripCover> createState() => _SideStripCoverState();
}

class _SideStripCoverState extends State<SideStripCover> {
  @override
  void initState() {
    super.initState();
    SideStrip.instance._addCover(this);
  }

  @override
  void dispose() {
    SideStrip.instance._removeCover(this);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
