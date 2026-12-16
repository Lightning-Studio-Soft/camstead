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
}
