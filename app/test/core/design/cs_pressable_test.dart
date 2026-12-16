import 'package:camstead/core/design/design.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

/// A mouse and a keyboard on the shared tappables (ADR 0108): the hand
/// cursor, the hover tint, the focus ring, Enter and Space.
void main() {
  CsHighlightPainter? highlight(WidgetTester tester, Key key) {
    // The pressable's own paint is the first one inside.
    final paint = tester
        .widgetList<CustomPaint>(
          find.descendant(
            of: find.byKey(key),
            matching: find.byType(CustomPaint),
          ),
        )
        .first;
    return paint.foregroundPainter as CsHighlightPainter?;
  }

  testWidgets('a mouse over it: the hand and the hover tint', (tester) async {
    await tester.pumpWidget(
      themedApp(
        Center(
          child: CsButton(key: const Key('b'), label: 'Save', onPressed: () {}),
        ),
      ),
    );
    expect(highlight(tester, const Key('b')), isNull);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: tester.getCenter(find.text('Save')));
    await tester.pumpAndSettle();
    expect(
      RendererBinding.instance.mouseTracker.debugDeviceActiveCursor(1),
      SystemMouseCursors.click,
    );
    final p = highlight(tester, const Key('b'))!;
    expect(p.hoverAmount, 1);
    expect(p.ring, isNull);
  });

  testWidgets('Tab gives it the ring, Enter and Space tap it', (tester) async {
    var taps = 0;
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: CsGroup(
            children: [
              CsRow(key: const Key('r'), title: 'Hub', onTap: () => taps++),
            ],
          ),
        ),
      ),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pumpAndSettle();
    final p = highlight(tester, const Key('r'))!;
    expect(p.ring, isNotNull);
    // Rows in a group: the ring inside, where the group doesn't clip it.
    expect(p.ringOutside, isFalse);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    expect(taps, 2);
  });

  testWidgets('disabled: no focus, no hand', (tester) async {
    await tester.pumpWidget(
      themedApp(
        const Center(
          child: CsButton(key: Key('b'), label: 'Save', onPressed: null),
        ),
      ),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pumpAndSettle();
    expect(highlight(tester, const Key('b')), isNull);
  });
}
