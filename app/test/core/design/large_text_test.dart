import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

/// Large text (v1 polish): a section header's action goes under its title,
/// a segmented control drops its icons, and an email keeps both ends.
void main() {
  Widget at(double scale, Widget child) => phone(
    spec: BuiltinPalettes.lagoon,
    scale: scale,
    Scaffold(body: child),
  );

  group('CsSectionHeader', () {
    Widget header() => CsSectionHeader(
      title: 'Cloud recording',
      actionLabel: "What's this?",
      onAction: () {},
    );

    testWidgets('keeps the action beside the title at normal size', (
      tester,
    ) async {
      await tester.pumpWidget(at(1, header()));
      final title = tester.getRect(find.text('Cloud recording'));
      final action = tester.getRect(find.text("What's this?"));
      expect(action.top, lessThan(title.bottom));
      expect(action.left, greaterThan(title.right));
    });

    testWidgets('stays on one line at 2x when a short title fits', (
      tester,
    ) async {
      await tester.pumpWidget(
        at(
          2,
          CsSectionHeader(title: 'Wi-Fi', actionLabel: 'Edit', onAction: () {}),
        ),
      );
      final title = tester.getRect(find.text('Wi-Fi'));
      final action = tester.getRect(find.text('Edit'));
      expect(action.top, lessThan(title.bottom));
      expect(action.left, greaterThan(title.right));
    });

    testWidgets('puts the action under the title at 2x, no word broken', (
      tester,
    ) async {
      await tester.pumpWidget(at(2, header()));
      final title = tester.getRect(find.text('Cloud recording'));
      final action = tester.getRect(find.text("What's this?"));
      expect(action.top, greaterThanOrEqualTo(title.bottom));
      // One line of the title: its two words wrap between words only.
      final lines = tester.renderObject<RenderParagraph>(
        find.text('Cloud recording'),
      );
      final plain = lines.text.toPlainText();
      expect(plain, 'Cloud recording');
      expect(
        lines.getBoxesForSelection(
          const TextSelection(baseOffset: 0, extentOffset: 5),
        ),
        hasLength(1),
        reason: '"Cloud" is whole on one line',
      );
    });
  });

  group('CsSegmented', () {
    Widget segmented() => CsSegmented<int>(
      selected: 0,
      onChanged: (_) {},
      segments: const [
        CsSegment(value: 0, label: 'Recent', icon: CsIcons.clock),
        CsSegment(value: 1, label: 'Saved', icon: CsIcons.bookmarkSimple),
        CsSegment(value: 2, label: 'Day', icon: CsIcons.calendar),
      ],
    );

    testWidgets('never breaks a label mid-word, even at 3x', (tester) async {
      for (final scale in [1.0, 2.0, 3.0]) {
        await tester.pumpWidget(at(scale, segmented()));
        for (final label in ['Recent', 'Saved', 'Day']) {
          final p = tester.renderObject<RenderParagraph>(find.text(label));
          final boxes = p.getBoxesForSelection(
            TextSelection(baseOffset: 0, extentOffset: label.length),
          );
          expect(
            boxes.map((b) => b.top).toSet(),
            hasLength(1),
            reason: '$label at ${scale}x is on one line',
          );
        }
      }
    });

    testWidgets('keeps its icons beside the labels at every size', (
      tester,
    ) async {
      for (final scale in [1.0, 2.0]) {
        await tester.pumpWidget(at(scale, segmented()));
        for (final (icon, label) in [
          (CsIcons.clock, 'Recent'),
          (CsIcons.bookmarkSimple, 'Saved'),
          (CsIcons.calendar, 'Day'),
        ]) {
          final i = tester.getRect(find.byIcon(icon));
          final t = tester.getRect(find.text(label));
          expect(
            i.right,
            lessThanOrEqualTo(t.left),
            reason: '$label at ${scale}x',
          );
          expect(
            i.center.dy,
            closeTo(t.center.dy, t.height),
            reason: '$label at ${scale}x',
          );
        }
      }
    });
  });

  group('CsFadeEnd', () {
    Widget row(int n) => CsFadeEnd(
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: Row(
          children: [
            for (var i = 0; i < n; i++) const SizedBox(width: 120, height: 40),
          ],
        ),
      ),
    );
    int fadeStops(WidgetTester tester) =>
        tester.state<CsFadeEndState>(find.byType(CsFadeEnd)).fading ? 3 : 2;

    testWidgets('fades only when the row overflows', (tester) async {
      await tester.pumpWidget(at(1, row(2)));
      await tester.pump();
      await tester.pump();
      expect(fadeStops(tester), 2, reason: 'everything fits');
      await tester.pumpWidget(at(1, row(8)));
      await tester.pump();
      await tester.pump();
      expect(fadeStops(tester), 3, reason: 'more to the end');
      await tester.drag(
        find.byType(SingleChildScrollView),
        const Offset(-2000, 0),
      );
      await tester.pump();
      await tester.pump();
      expect(fadeStops(tester), 2, reason: 'scrolled to the end');
    });
  });

  group('CsMiddleEllipsis', () {
    testWidgets('shows all of it when it fits', (tester) async {
      await tester.pumpWidget(
        at(1, const SizedBox(width: 300, child: CsMiddleEllipsis('a@b.com'))),
      );
      expect(find.text('a@b.com'), findsOneWidget);
    });

    testWidgets('keeps both ends when it does not', (tester) async {
      const email = 'someone.with.a.long.name@example-domain.com';
      await tester.pumpWidget(
        at(1, const SizedBox(width: 120, child: CsMiddleEllipsis(email))),
      );
      final shown = tester.widget<Text>(find.byType(Text)).data!;
      expect(shown, contains('…'));
      expect(shown, startsWith('s'));
      expect(shown, endsWith('.com'));
      expect(tester.getSize(find.byType(Text)).width, lessThanOrEqualTo(120));
    });
  });
}
