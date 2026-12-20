import 'package:camstead/core/design/design.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

void main() {
  Widget host(Widget child, {double scale = 1, bool reduce = false}) =>
      themedApp(
        Builder(
          builder: (context) => MediaQuery(
            data: MediaQuery.of(context).copyWith(
              textScaler: TextScaler.linear(scale),
              disableAnimations: reduce,
            ),
            child: Center(child: child),
          ),
        ),
      );

  testWidgets('turns, from the theme, with the label a screen reader says', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    await tester.pumpWidget(host(const CsSpinner(label: 'Loading')));
    final p = tester.widget<CircularProgressIndicator>(
      find.byType(CircularProgressIndicator),
    );
    expect(p.value, isNull, reason: 'turning');
    expect(tester.getSize(find.byType(CsSpinner)), const Size(24, 24));
    expect(find.bySemanticsLabel('Loading'), findsOneWidget);
    handle.dispose();
  });

  testWidgets('without a label it says nothing: words beside it do', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    await tester.pumpWidget(host(const CsSpinner()));
    expect(tester.getSemantics(find.byType(CsSpinner)).label, isEmpty);
    handle.dispose();
  });

  testWidgets('grows with the text, up to double', (tester) async {
    await tester.pumpWidget(host(const CsSpinner(size: 40), scale: 1.5));
    expect(tester.getSize(find.byType(CsSpinner)).width, 60);
    await tester.pumpWidget(host(const CsSpinner(size: 40), scale: 3));
    expect(tester.getSize(find.byType(CsSpinner)).width, 80);
  });

  testWidgets('reduce motion: it stands still, an open ring', (tester) async {
    await tester.pumpWidget(host(const CsSpinner(), reduce: true));
    final p = tester.widget<CircularProgressIndicator>(
      find.byType(CircularProgressIndicator),
    );
    expect(p.value, isNotNull);
    // Nothing is animating: the frame settles.
    await tester.pumpAndSettle();
  });

  testWidgets('on media it uses the on-scrim color', (tester) async {
    await tester.pumpWidget(host(const CsSpinner(onMedia: true)));
    final p = tester.widget<CircularProgressIndicator>(
      find.byType(CircularProgressIndicator),
    );
    final c = tester.element(find.byType(CsSpinner)).cs.colors;
    expect(p.color, c.onScrim);
  });
}
