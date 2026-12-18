import 'dart:async';

import 'package:camstead/core/push/alert_routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

/// Alert taps don't stack screens (2026-12-10): Back goes to
/// where the person was before the first alert.
void main() {
  late GoRouter router;
  late AlertRoutes alerts;

  Widget page(String name) => Scaffold(body: Text(name));

  Future<void> start(WidgetTester tester) async {
    router = GoRouter(
      initialLocation: '/cameras',
      routes: [
        GoRoute(path: '/cameras', builder: (_, _) => page('cameras')),
        GoRoute(path: '/settings', builder: (_, _) => page('settings')),
        GoRoute(
          path: '/event/:id',
          builder: (_, s) => page('event ${s.pathParameters['id']}'),
        ),
        GoRoute(
          path: '/camera/:id',
          builder: (_, s) => page('camera ${s.pathParameters['id']}'),
        ),
        GoRoute(path: '/requests', builder: (_, _) => page('requests')),
      ],
    );
    addTearDown(router.dispose);
    alerts = AlertRoutes(() => router);
    await tester.pumpWidget(MaterialApp.router(routerConfig: router));
    await tester.pumpAndSettle();
  }

  Future<void> back(WidgetTester tester) async {
    router.pop();
    await tester.pumpAndSettle();
  }

  String top() => router.state.uri.toString();

  testWidgets('three alert taps, then Back: where the person was', (
    tester,
  ) async {
    await start(tester);
    // The person was in Settings.
    unawaited(router.push<void>('/settings'));
    await tester.pumpAndSettle();
    alerts.open('/event/e1');
    await tester.pumpAndSettle();
    alerts.open('/camera/c1?answer=1');
    await tester.pumpAndSettle();
    alerts.open('/requests');
    await tester.pumpAndSettle();
    expect(find.text('requests'), findsOneWidget);
    await back(tester);
    expect(top(), '/settings');
    expect(find.text('settings'), findsOneWidget);
    await back(tester);
    expect(top(), '/cameras');
  });

  testWidgets('the same event twice opens one screen', (tester) async {
    await start(tester);
    alerts.open('/event/e1');
    await tester.pumpAndSettle();
    alerts.open('/event/e1');
    await tester.pumpAndSettle();
    expect(top(), '/event/e1');
    await back(tester);
    expect(top(), '/cameras');
    expect(router.canPop(), isFalse);
  });

  testWidgets('after Back, the next alert opens over where they are', (
    tester,
  ) async {
    await start(tester);
    alerts.open('/event/e1');
    await tester.pumpAndSettle();
    await back(tester);
    unawaited(router.push<void>('/settings'));
    await tester.pumpAndSettle();
    alerts.open('/event/e2');
    await tester.pumpAndSettle();
    expect(find.text('event e2'), findsOneWidget);
    await back(tester);
    expect(top(), '/settings', reason: 'their flow is kept');
  });

  testWidgets('a screen they opened from an alert stays under the next', (
    tester,
  ) async {
    await start(tester);
    alerts.open('/event/e1');
    await tester.pumpAndSettle();
    // From the event, its camera.
    unawaited(router.push<void>('/camera/c1'));
    await tester.pumpAndSettle();
    alerts.open('/event/e2');
    await tester.pumpAndSettle();
    await back(tester);
    expect(top(), '/camera/c1');
  });

  group("a ring tapped while that camera's page is on top (2026-12-17)", () {
    /// Camera pages "open now": a tap for one of them is taken by it.
    /// A page is 'c1', the pane beside the list 'c1 pane'.
    final taken = <String>[];
    var pages = <String>{};

    Future<void> startWithPages(WidgetTester tester) async {
      taken.clear();
      pages = {};
      await start(tester);
      alerts = AlertRoutes(
        () => router,
        ringToPage: (id, {required talk, required spot}) {
          if (!pages.contains(spot == RingSpot.pane ? '$id pane' : id)) {
            return false;
          }
          taken.add('$id ${talk ? 'answer' : 'ring'}');
          return true;
        },
      );
    }

    testWidgets('the same ring page on top: it is told, nothing opens', (
      tester,
    ) async {
      await startWithPages(tester);
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      pages.add('c1');
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      expect(taken, ['c1 ring']);
      expect(top(), '/camera/c1?ring=1');
      await back(tester);
      expect(top(), '/cameras', reason: 'one page, not two');
    });

    testWidgets("an Answer with that camera's ring page on top: it talks", (
      tester,
    ) async {
      await startWithPages(tester);
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      pages.add('c1');
      alerts.open('/camera/c1?answer=1');
      await tester.pumpAndSettle();
      expect(taken, ['c1 answer']);
      expect(top(), '/camera/c1?ring=1');
      // The page is still the first alert's: the next alert replaces it.
      alerts.open('/event/e1');
      await tester.pumpAndSettle();
      await back(tester);
      expect(top(), '/cameras');
    });

    testWidgets("the camera's plain page on top: told, not stacked again", (
      tester,
    ) async {
      await startWithPages(tester);
      unawaited(router.push<void>('/camera/c1'));
      await tester.pumpAndSettle();
      pages.add('c1');
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      expect(taken, ['c1 ring']);
      expect(top(), '/camera/c1');
      await back(tester);
      expect(top(), '/cameras');
    });

    testWidgets("another camera's page on top: the ring opens its own", (
      tester,
    ) async {
      await startWithPages(tester);
      unawaited(router.push<void>('/camera/c2'));
      await tester.pumpAndSettle();
      pages.add('c2');
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      expect(taken, isEmpty);
      expect(top(), '/camera/c1?ring=1');
      await back(tester);
      expect(top(), '/camera/c2', reason: 'the page they were on is kept');
    });

    testWidgets('a page that took nothing: as before, nothing new opens', (
      tester,
    ) async {
      await startWithPages(tester);
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      expect(top(), '/camera/c1?ring=1');
      await back(tester);
      expect(top(), '/cameras');
    });

    testWidgets(
      'the list on top, its pane showing that camera: told, no page',
      (tester) async {
        await startWithPages(tester);
        // Wide layouts: a camera opened by hand is the pane beside the list.
        pages.add('c1 pane');
        expect(top(), '/cameras');
        alerts.open('/camera/c1?ring=1');
        await tester.pumpAndSettle();
        expect(taken, ['c1 ring']);
        expect(top(), '/cameras', reason: 'no second page');
        alerts.open('/camera/c1?answer=1');
        await tester.pumpAndSettle();
        expect(taken, ['c1 ring', 'c1 answer']);
        expect(top(), '/cameras');
      },
    );

    testWidgets('the list on top, its pane showing another camera: a page', (
      tester,
    ) async {
      await startWithPages(tester);
      pages.add('c2 pane');
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      expect(taken, isEmpty);
      expect(top(), '/camera/c1?ring=1');
      await back(tester);
      expect(top(), '/cameras');
    });

    testWidgets('the list covered (Settings on top): the ring opens a page', (
      tester,
    ) async {
      await startWithPages(tester);
      pages.add('c1 pane');
      unawaited(router.push<void>('/settings'));
      await tester.pumpAndSettle();
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      expect(taken, isEmpty);
      expect(top(), '/camera/c1?ring=1');
    });

    testWidgets('an event on top is never given to a camera page', (
      tester,
    ) async {
      await startWithPages(tester);
      pages.add('c1');
      alerts.open('/event/e1');
      await tester.pumpAndSettle();
      alerts.open('/camera/c1?ring=1');
      await tester.pumpAndSettle();
      expect(taken, isEmpty);
      expect(top(), '/camera/c1?ring=1');
    });
  });
}
