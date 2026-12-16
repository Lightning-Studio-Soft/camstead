import 'dart:async';

import 'package:camstead/core/router/shell_scaffold.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

/// Two tabs can show the same page (a stale event link lands on History
/// over Cameras). The shell is one route, so only the tab in view may fly
/// its Heroes; the journey history-open-clip threw "multiple heroes that
/// share the same tag".
void main() {
  Widget tab(String name) => Scaffold(
    body: Column(
      children: [
        Text(name),
        const Hero(tag: 'clip.1', child: SizedBox(width: 40, height: 40)),
      ],
    ),
  );

  testWidgets("a page pushed over the tabs flies only the visible tab's Hero", (
    tester,
  ) async {
    final root = GlobalKey<NavigatorState>();
    final router = GoRouter(
      navigatorKey: root,
      initialLocation: '/a',
      routes: [
        StatefulShellRoute(
          builder: (_, _, shell) => shell,
          navigatorContainerBuilder: (_, shell, children) =>
              FadeThroughBranches(
                index: shell.currentIndex,
                children: children,
              ),
          branches: [
            StatefulShellBranch(
              routes: [GoRoute(path: '/a', builder: (_, _) => tab('a'))],
            ),
            StatefulShellBranch(
              routes: [GoRoute(path: '/b', builder: (_, _) => tab('b'))],
            ),
          ],
        ),
        GoRoute(
          path: '/player',
          parentNavigatorKey: root,
          builder: (_, _) => const Scaffold(
            body: Hero(tag: 'clip.1', child: SizedBox(width: 200, height: 200)),
          ),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(MaterialApp.router(routerConfig: router));
    router.go('/b');
    await tester.pumpAndSettle();

    unawaited(router.push<void>('/player'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    expect(tester.takeException(), isNull);
    await tester.pumpAndSettle();
    expect(find.text('b'), findsNothing);

    router.pop();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    expect(tester.takeException(), isNull);
    await tester.pumpAndSettle();
    expect(find.text('b'), findsOneWidget);
  });
}
