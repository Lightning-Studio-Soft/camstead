import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../../helpers/duo.dart';

/// A page's bar and the strip beside an iPhone Duo's camera, without the
/// app: menus, badges, what is under a cover.
void main() {
  final did = <String>[];

  setUp(() {
    did.clear();
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(SideStrip.debugChannel, (_) async => null);
  });
  tearDown(() {
    SideStrip.instance.debugReset();
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(SideStrip.debugChannel, null);
  });

  Future<void> pump(
    WidgetTester tester, {
    List<Widget> actions = const [],
    Duo duo = Duo.closed,
    Widget Function(Widget app)? over,
  }) async {
    addTearDown(tester.view.reset);
    holdDuo(tester, duo);
    await tester.pumpWidget(
      MaterialApp(
        theme: ThemeEngine.build(BuiltinPalettes.lagoon, const Appearance()),
        navigatorObservers: [SideStripObserver()],
        builder: (context, child) =>
            SideStripFrame(child: over == null ? child! : over(child!)),
        home: Scaffold(
          appBar: CsAppBar(title: const Text('Page'), actions: actions),
          body: const SizedBox.expand(),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  List<Map<Object?, Object?>> actions() =>
      (SideStrip.instance.debugShown!['actions']! as List).cast();

  testWidgets("a menu's rows are the app's own, and picking one too", (
    tester,
  ) async {
    await pump(
      tester,
      actions: [
        PopupMenuButton<String>(
          tooltip: 'More',
          onSelected: did.add,
          itemBuilder: (_) => [
            const PopupMenuItem(value: 'rename', child: Text('Rename')),
            const PopupMenuDivider(),
            PopupMenuItem(
              onTap: () => did.add('tapped'),
              child: const Text('Remove'),
            ),
          ],
        ),
      ],
    );
    final button = actions().single;
    expect(button['menu'], isTrue);
    expect(button['title'], 'More');

    Future<Map<Object?, Object?>> open() async {
      final asked = SideStrip.instance.debugCall(
        MethodCall('menu', button['id']),
      );
      await tester.pumpAndSettle();
      return (await asked)! as Map<Object?, Object?>;
    }

    final rows = ((await open())['rows']! as List)
        .cast<Map<Object?, Object?>>();
    expect(rows.map((r) => r['title']), [
      'Rename',
      'Remove',
    ], reason: "a divider isn't a row");
    for (final row in rows) {
      final opening = (await open())['opening'];
      await SideStrip.instance.debugCall(
        MethodCall('pick', {'opening': opening, 'index': row['index']}),
      );
    }
    expect(did, ['rename', 'tapped']);
  });

  testWidgets('a count on a button is on the strip too', (tester) async {
    await pump(
      tester,
      actions: [
        Badge(
          label: const Text('3'),
          child: IconButton(
            tooltip: 'Requests',
            icon: const Icon(CsIcons.bell),
            onPressed: () => did.add('requests'),
          ),
        ),
      ],
    );
    expect(actions().single['badge'], '3');
    tapStrip('Requests');
    expect(did, ['requests']);
  });

  testWidgets('a button that is off does nothing from the strip', (
    tester,
  ) async {
    await pump(
      tester,
      actions: [
        const IconButton(
          tooltip: 'Save',
          icon: Icon(CsIcons.check),
          onPressed: null,
        ),
      ],
    );
    expect(actions().single['enabled'], isFalse);
    tapStrip('Save');
    expect(tester.takeException(), isNull);
  });

  testWidgets('under App lock the strip is empty', (tester) async {
    final refresh = IconButton(
      tooltip: 'Refresh',
      icon: const Icon(CsIcons.check),
      onPressed: () => did.add('refresh'),
    );
    await pump(tester, actions: [refresh]);
    expect(strip.actions, ['Refresh']);
    final id = actions().single['id']! as String;
    await pump(
      tester,
      actions: [refresh],
      over: (app) => Stack(
        children: [
          app,
          const SideStripCover(child: ColoredBox(color: Colors.black)),
        ],
      ),
    );
    expect(strip.actions, isEmpty);
    SideStrip.instance.debugTap(id);
    expect(did, isEmpty);
  });

  testWidgets('the notch of any other iPhone is no strip', (tester) async {
    await pump(
      tester,
      duo: Duo.phoneOnSide,
      actions: [
        IconButton(
          key: const Key('refresh'),
          tooltip: 'Refresh',
          icon: const Icon(CsIcons.check),
          onPressed: () {},
        ),
      ],
    );
    expect(find.byKey(const Key('refresh')).hitTestable(), findsOneWidget);
  });

  testWidgets("a header's background goes on under the strip", (tester) async {
    const wash = Key('wash');
    addTearDown(tester.view.reset);
    for (final duo in [Duo.closed, Duo.closedOnOtherSide]) {
      holdDuo(tester, duo);
      await tester.pumpWidget(
        MaterialApp(
          theme: ThemeEngine.build(BuiltinPalettes.lagoon, const Appearance()),
          navigatorObservers: [SideStripObserver()],
          builder: (context, child) => SideStripFrame(child: child!),
          home: const Scaffold(
            body: Align(
              alignment: Alignment.topCenter,
              child: SideStripWash(
                background: ColoredBox(color: Colors.teal),
                child: SizedBox(key: wash, height: 100, width: 2000),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final left = duo.edge == SideStripEdge.left;
      expect(
        tester.getRect(find.byKey(wash)).width,
        duo.app.width,
        reason: 'the page itself stays beside the strip',
      );
      final covered = [
        for (final element
            in find
                .byWidgetPredicate(
                  (w) => w is ColoredBox && w.color == Colors.teal,
                )
                .evaluate())
          (element.renderObject! as RenderBox).localToGlobal(Offset.zero) &
              (element.renderObject! as RenderBox).size,
      ];
      final edge = left ? 1.0 : duo.size.width - 1;
      expect(
        covered.any((r) => r.contains(Offset(edge, 50))),
        isTrue,
        reason: '${duo.name}: $covered',
      );
    }
  });
}
