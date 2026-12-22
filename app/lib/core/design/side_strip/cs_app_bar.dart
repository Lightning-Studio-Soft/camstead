import 'dart:async';

import 'package:camstead/core/design/cs_button.dart';
import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/design/cs_list_detail.dart';
import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// The app's bar: Flutter's [AppBar], and beside an iPhone Duo's camera
/// only its title and what has words in it ([SideStripButtons]): its Back or
/// Close and its icon buttons are iOS's own there. Use it in every page in
/// place of [AppBar] (`test/core/design/side_strip/app_bars_test.dart`).
///
/// A page that was beside a list and has the window alone (a phone folded,
/// a tablet turned) gets a Close: there is no list to pick from any more.
class CsAppBar extends StatelessWidget implements PreferredSizeWidget {
  const CsAppBar({this.title, this.leading, this.actions, super.key});

  final Widget? title;
  final Widget? leading;
  final List<Widget>? actions;

  @override
  Size get preferredSize => const Size.fromHeight(kToolbarHeight);

  @override
  Widget build(BuildContext context) {
    var leading = this.leading;
    if (leading == null &&
        CsPane.maybeOf(context) != null &&
        !CsListDetail.twoPanes(context)) {
      leading = IconButton(
        key: const Key('pane.close'),
        tooltip: context.l10n.commonClose,
        icon: const Icon(CsIcons.x),
        onPressed: () => closePage<void>(context),
      );
    }
    return SideStripButtons(
      leading: leading,
      implyBack: true,
      actions: actions ?? const [],
      builder: (context, buttons) => AppBar(
        automaticallyImplyLeading: !buttons.inStrip,
        leading: buttons.inStrip ? null : leading,
        title: title,
        titleSpacing: SideStripScope.leftMargin(
          context,
          NavigationToolbar.kMiddleSpacing,
        ),
        actions: buttons.inStrip
            ? [?buttons.leading, ...buttons.actions]
            : actions,
      ),
    );
  }
}

/// What [SideStripButtons] gives its builder: the buttons to lay out as
/// ever, or, while the strip has them, the same ones unseen (`inStrip`).
typedef SideStripLaidOut = ({
  Widget? leading,
  List<Widget> actions,
  bool inStrip,
});

/// A page's own header (live view, the Cameras tab) or bar ([CsAppBar]):
/// [leading] and [actions] are laid out by [builder], and beside an iPhone
/// Duo's camera ([SideStripScope]) they are iOS's own buttons in the strip,
/// as Apple's apps have them.
///
/// The app's buttons stay built, unseen, so whatever they follow (being
/// disabled, a busy ring) goes on as it is, and what they do is theirs.
class SideStripButtons extends StatefulWidget {
  const SideStripButtons({
    required this.builder,
    this.leading,
    this.actions = const [],
    this.implyBack = false,
    super.key,
  });

  final Widget? leading;
  final List<Widget> actions;

  /// Without a [leading], Back or Close when the page can go, as [AppBar]
  /// has by itself.
  final bool implyBack;
  final Widget Function(BuildContext context, SideStripLaidOut buttons) builder;

  @override
  State<SideStripButtons> createState() => _SideStripButtonsState();
}

class _SideStripButtonsState extends State<SideStripButtons>
    implements SideStripBarSource, SideStripActionHost {
  // The bar moves between the two layouts rather than being built again: a
  // search field in it keeps its focus when the phone is opened.
  final GlobalKey<State<StatefulWidget>> _barKey = GlobalKey();
  final _leadingKey = GlobalKey<_UnseenState>();
  final _actionKeys = <GlobalKey<_UnseenState>>[];
  bool _added = false;

  @override
  final int serial = SideStrip.newSerial();

  @override
  Color? get color =>
      context.findAncestorWidgetOfExactType<Scaffold>()?.backgroundColor ??
      Theme.of(context).scaffoldBackgroundColor;

  void _follow(bool active) {
    if (active == _added) return;
    _added = active;
    active
        ? SideStrip.instance.addBar(this)
        : SideStrip.instance.removeBar(this);
  }

  @override
  void dispose() {
    _follow(false);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final route = ModalRoute.of(context);
    // A bar in a sheet or a dialog belongs to it, not to the screen's edge.
    final active =
        SideStripScope.isActive(context) && route is! PopupRoute<Object?>;
    _follow(active);
    final actions = widget.actions;
    while (_actionKeys.length < actions.length) {
      _actionKeys.add(GlobalKey());
    }
    return KeyedSubtree(
      key: _barKey,
      child: widget.builder(
        context,
        !active
            ? (leading: widget.leading, actions: actions, inStrip: false)
            : (
                leading: widget.leading == null
                    ? null
                    : _Unseen(key: _leadingKey, child: widget.leading!),
                actions: [
                  for (final (index, action) in actions.indexed)
                    _Unseen(key: _actionKeys[index], child: action),
                ],
                inStrip: true,
              ),
      ),
    );
  }

  @override
  SideStripAction? readLeading() {
    if (widget.leading != null) {
      return _leadingKey.currentState?.read('leading').firstOrNull;
    }
    final route = ModalRoute.of(context);
    if (!widget.implyBack || route == null || !route.impliesAppBarDismissal) {
      return null;
    }
    // As AppBar's own: a cross on a page that came up over the others.
    final close = route is PageRoute<Object?> && route.fullscreenDialog;
    final l10n = MaterialLocalizations.of(context);
    return SideStripAction(
      id: close ? 'close' : 'back',
      title: close ? l10n.closeButtonTooltip : l10n.backButtonTooltip,
      icon: close ? CsIcons.x : CsIcons.arrowLeft,
      onPressed: () {
        if (mounted) Navigator.maybePop(context);
      },
      host: this,
      element: context,
    );
  }

  @override
  List<SideStripAction> readActions() => [
    // A leading with more than one button: the first is the strip's top.
    ...?_leadingKey.currentState?.read('leading').skip(1),
    for (final (index, _) in widget.actions.indexed)
      ...?_actionKeys[index].currentState?.read('action$index'),
  ];

  @override
  Future<List<SideStripRow?>> readRows(
    List<PopupMenuEntry<Object?>> entries,
  ) async => const [];
}

/// An action of the bar, built but not shown while the strip has its
/// buttons; shown where it was when it is more than icons (words, a
/// spinner), which the strip can't hold.
class _Unseen extends StatefulWidget {
  const _Unseen({required this.child, super.key});

  final Widget child;

  @override
  State<_Unseen> createState() => _UnseenState();
}

class _UnseenState extends State<_Unseen> implements SideStripActionHost {
  final GlobalKey<State<StatefulWidget>> _childKey = GlobalKey();
  bool _shown = false;
  List<PopupMenuEntry<Object?>> _entries = const [];
  List<GlobalKey> _entryKeys = const [];

  List<SideStripAction> read(String id) {
    final root = _childKey.currentContext as Element?;
    if (root == null) return const [];
    final buttons = SideStripReader.buttons(root);
    _show(buttons == null);
    if (buttons == null) return const [];
    return [
      for (final (index, (element, badge)) in buttons.indexed)
        _action(element, '$id.$index', badge),
    ];
  }

  /// Read after a frame was built: the bar follows in the next.
  void _show(bool shown) {
    if (shown == _shown) return;
    _shown = shown;
    scheduleMicrotask(() {
      if (mounted) setState(() {});
    });
  }

  SideStripAction _action(Element element, String position, String? badge) {
    final widget = element.widget;
    final key = widget.key;
    // Its own name keeps a button itself when others come and go before it;
    // without one, its place and what it says do: a tap on its way must not
    // find another button that moved there.
    String named(String title) =>
        key is ValueKey<String> ? key.value : '$position $title';
    final icon = SideStripReader.icon(element)!;
    if (widget is IconButton) {
      final color = widget.style?.backgroundColor?.resolve(const {});
      return SideStripAction(
        id: named(widget.tooltip ?? ''),
        title: widget.tooltip ?? '',
        icon: icon,
        badge: badge,
        onPressed: widget.onPressed,
        prominent: color != null && color.a > 0.5,
        host: this,
        element: element,
      );
    }
    if (widget is CsCircleButton) {
      return SideStripAction(
        id: named(widget.semanticsLabel),
        title: widget.semanticsLabel,
        icon: icon,
        badge: badge,
        onPressed: widget.onPressed,
        host: this,
        element: element,
      );
    }
    final menu = widget as PopupMenuButton;
    final title =
        menu.tooltip ?? MaterialLocalizations.of(context).showMenuTooltip;
    return SideStripAction(
      id: named(title),
      title: title,
      icon: icon,
      badge: badge,
      menu: menu.enabled ? _menuOf(menu) : null,
      host: this,
      element: element,
    );
  }

  // PopupMenuButton<String>'s callbacks take a String: read untyped.
  // ignore_for_file: avoid_dynamic_calls
  static SideStripMenu _menuOf(dynamic menu) => SideStripMenu(
    opened: menu.onOpened as VoidCallback?,
    entries: (context) =>
        (menu.itemBuilder(context) as List).cast<PopupMenuEntry<Object?>>(),
    selected: (value) => (menu.onSelected as Function?)?.call(value),
  );

  @override
  Future<List<SideStripRow?>> readRows(
    List<PopupMenuEntry<Object?>> entries,
  ) async {
    setState(() {
      _entries = entries;
      _entryKeys = [for (final _ in entries) GlobalKey()];
    });
    await WidgetsBinding.instance.endOfFrame;
    final rows = [
      for (final key in _entryKeys)
        if (key.currentContext case final Element element)
          SideStripReader.row(element)
        else
          null,
    ];
    if (mounted) {
      setState(() {
        _entries = const [];
        _entryKeys = const [];
      });
    }
    return rows;
  }

  @override
  Widget build(BuildContext context) => Stack(
    alignment: Alignment.center,
    children: [
      Offstage(
        offstage: !_shown,
        child: ExcludeFocus(
          excluding: !_shown,
          child: KeyedSubtree(key: _childKey, child: widget.child),
        ),
      ),
      if (_entries.isNotEmpty)
        Offstage(
          child: SizedBox(
            width: 320,
            height: 1,
            child: OverflowBox(
              maxHeight: double.infinity,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  for (final (index, entry) in _entries.indexed)
                    KeyedSubtree(key: _entryKeys[index], child: entry),
                ],
              ),
            ),
          ),
        ),
    ],
  );
}
