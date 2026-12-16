import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/router/app_shortcuts.dart';
import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/router/shell_scaffold.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

/// The adaptive layout (ADR 0108): window classes, the tabs' bar and rail,
/// two panes, and the keys every page has.
void main() {
  Future<void> sized(WidgetTester tester, Size size) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
  }

  /// The width [MediaQuery] gives the body.
  double? bodyWidth;
  final body = Builder(
    builder: (context) {
      bodyWidth = MediaQuery.sizeOf(context).width;
      return const SizedBox.expand();
    },
  );

  test('window classes at the breakpoints', () {
    expect(CsWindow.ofWidth(599), CsWindow.compact);
    expect(CsWindow.ofWidth(600), CsWindow.medium);
    expect(CsWindow.ofWidth(839), CsWindow.medium);
    expect(CsWindow.ofWidth(840), CsWindow.expanded);
    expect(CsWindow.ofWidth(1199), CsWindow.expanded);
    expect(CsWindow.ofWidth(1200), CsWindow.large);
  });

  group('tabs', () {
    Future<int?> pump(WidgetTester tester, Size size) async {
      await sized(tester, size);
      int? picked;
      await tester.pumpWidget(
        themedApp(
          CsTabsScaffold(index: 0, onSelect: (i) => picked = i, body: body),
        ),
      );
      return picked;
    }

    testWidgets('a phone in portrait: the bottom bar', (tester) async {
      await pump(tester, const Size(390, 844));
      expect(find.byType(NavigationBar), findsOneWidget);
      expect(find.byType(NavigationRail), findsNothing);
      expect(bodyWidth, 390);
    });

    testWidgets('a phone in landscape: the rail', (tester) async {
      await pump(tester, const Size(844, 390));
      expect(find.byType(NavigationBar), findsNothing);
      final rail = tester.widget<NavigationRail>(find.byType(NavigationRail));
      expect(rail.extended, isFalse);
      // The body is laid out as wide as the area beside the rail.
      final railWidth = tester.getSize(find.byKey(const Key('tabs.rail')));
      expect(bodyWidth, 844 - railWidth.width);
    });

    testWidgets('a tablet: the rail with labels under the icons', (
      tester,
    ) async {
      await pump(tester, const Size(1180, 820));
      final rail = tester.widget<NavigationRail>(find.byType(NavigationRail));
      expect(rail.extended, isFalse);
      expect(find.text('History'), findsOneWidget);
    });

    testWidgets('a large window: the extended rail', (tester) async {
      await pump(tester, const Size(1440, 900));
      final rail = tester.widget<NavigationRail>(find.byType(NavigationRail));
      expect(rail.extended, isTrue);
      expect(rail.labelType, NavigationRailLabelType.none);
      expect(tester.getSize(find.byKey(const Key('tabs.rail'))).width, 232);
    });

    testWidgets('the rail switches tabs', (tester) async {
      await sized(tester, const Size(1180, 820));
      int? picked;
      await tester.pumpWidget(
        themedApp(
          CsTabsScaffold(index: 0, onSelect: (i) => picked = i, body: body),
        ),
      );
      await tester.tap(find.byKey(const Key('tab.settings')));
      expect(picked, 2);
    });
  });

  group('list and page', () {
    Widget panes({Widget? detail, void Function([Object?])? onClose}) =>
        CsTabsScaffold(
          index: 0,
          onSelect: (_) {},
          body: CsListDetail(
            list: const Text('list'),
            detail: detail,
            empty: const Text('pick'),
            onClose: onClose ?? ([_]) {},
          ),
        );

    testWidgets('two panes from expanded, the page in its own width', (
      tester,
    ) async {
      await sized(tester, const Size(1180, 820));
      await tester.pumpWidget(themedApp(panes(detail: body)));
      expect(find.text('list'), findsOneWidget);
      final railWidth = tester.getSize(find.byKey(const Key('tabs.rail')));
      final area = 1180 - railWidth.width;
      final list = CsListDetail.listWidth(area, bigText: false);
      // A divider of 1 between the panes.
      expect(bodyWidth, area - list - 1);
    });

    testWidgets('nothing picked: the placeholder', (tester) async {
      await sized(tester, const Size(1180, 820));
      await tester.pumpWidget(themedApp(panes()));
      expect(find.text('pick'), findsOneWidget);
    });

    testWidgets('one pane on a medium window and in a short one', (
      tester,
    ) async {
      for (final size in [const Size(820, 1180), const Size(956, 440)]) {
        await sized(tester, size);
        await tester.pumpWidget(themedApp(panes()));
        expect(find.text('list'), findsOneWidget, reason: '$size');
        expect(find.text('pick'), findsNothing, reason: '$size');
      }
    });

    testWidgets('a window that narrows keeps the open page, alone', (
      tester,
    ) async {
      final page = GlobalKey<State<StatefulWidget>>();
      Widget open() => panes(
        detail: StatefulBuilder(key: page, builder: (_, _) => body),
      );
      await sized(tester, const Size(1180, 820));
      await tester.pumpWidget(themedApp(open()));
      final state = page.currentState;
      expect(find.text('list'), findsOneWidget);
      // Turned to portrait: the page alone, the same state (a live video
      // goes on), as wide as the area beside the rail.
      await sized(tester, const Size(820, 1180));
      await tester.pumpWidget(themedApp(open()));
      expect(find.text('list'), findsNothing);
      expect(page.currentState, same(state));
      final railWidth = tester.getSize(find.byKey(const Key('tabs.rail')));
      expect(bodyWidth, 820 - railWidth.width);
    });

    testWidgets('2× text: two panes only from large', (tester) async {
      Widget big(Widget child) => Builder(
        builder: (context) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child,
        ),
      );
      await sized(tester, const Size(1180, 820));
      await tester.pumpWidget(themedApp(big(panes())));
      expect(find.text('pick'), findsNothing);
      expect(find.text('list'), findsOneWidget);
      await sized(tester, const Size(1440, 900));
      await tester.pumpWidget(themedApp(big(panes())));
      expect(find.text('pick'), findsOneWidget);
    });

    testWidgets('a page in a pane closes itself into the selection', (
      tester,
    ) async {
      await sized(tester, const Size(1180, 820));
      Object? closedWith = 'open';
      await tester.pumpWidget(
        themedApp(
          panes(
            detail: Builder(
              builder: (context) => TextButton(
                onPressed: () => closePage(context, true),
                child: const Text('delete'),
              ),
            ),
            onClose: ([result]) => closedWith = result,
          ),
        ),
      );
      await tester.tap(find.text('delete'));
      expect(closedWith, isTrue);
    });
  });

  group('keys', () {
    late List<String> went;
    late GlobalKey<NavigatorState> navigator;

    setUp(() {
      went = [];
    });

    /// The app's root navigator under the shortcuts, as `app.dart` has it.
    Widget keyed(Widget home) => themedApp(
      Builder(
        builder: (context) => AppShortcuts(
          go: went.add,
          child: Navigator(
            key: navigator = rootNavigatorKey,
            onGenerateRoute: (_) =>
                MaterialPageRoute<void>(builder: (context) => home),
          ),
        ),
      ),
    );

    testWidgets('⌘ or Ctrl with 1, 2, 3 and "," open the tabs', (tester) async {
      await tester.pumpWidget(keyed(const Scaffold(body: Text('home'))));
      await tester.pump();
      for (final (key, mod) in [
        (LogicalKeyboardKey.digit2, LogicalKeyboardKey.controlLeft),
        (LogicalKeyboardKey.digit1, LogicalKeyboardKey.metaLeft),
        (LogicalKeyboardKey.digit3, LogicalKeyboardKey.controlLeft),
        (LogicalKeyboardKey.comma, LogicalKeyboardKey.metaLeft),
      ]) {
        await tester.sendKeyDownEvent(mod);
        await tester.sendKeyEvent(key);
        await tester.sendKeyUpEvent(mod);
      }
      expect(went, ['/history', '/cameras', '/settings', '/settings']);
    });

    testWidgets('Esc: back from a page, a sheet first, then the pane', (
      tester,
    ) async {
      await sized(tester, const Size(1180, 820));
      var paneOpen = true;
      await tester.pumpWidget(
        keyed(
          StatefulBuilder(
            builder: (context, setState) => CsListDetail(
              list: const Text('list'),
              detail: paneOpen ? const Text('page') : null,
              empty: const Text('pick'),
              onClose: ([_]) => setState(() => paneOpen = false),
            ),
          ),
        ),
      );
      await tester.pump();
      navigator.currentState!.push(
        MaterialPageRoute<void>(builder: (_) => const Text('pushed')),
      );
      await tester.pumpAndSettle();
      final context = tester.element(find.text('pushed'));
      unawaited(
        showModalBottomSheet<void>(
          context: context,
          builder: (_) => const Text('sheet'),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('sheet'), findsOneWidget);

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.text('sheet'), findsNothing);
      expect(find.text('pushed'), findsOneWidget);

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.text('pushed'), findsNothing);
      expect(find.text('page'), findsOneWidget);

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.text('page'), findsNothing);
      expect(find.text('pick'), findsOneWidget);
    });
  });
}
