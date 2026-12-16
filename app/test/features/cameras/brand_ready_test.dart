import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A hub from before the "Get it ready" lines: brands with none.
class _NoReady extends FakeHubRepository {
  _NoReady() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CatalogResponse>> catalog() async {
    final full = demoCatalog();
    return Ok(
      CatalogResponse([
        for (final b in full.brands)
          CatalogBrand(name: b.name, aliases: b.aliases, presets: b.presets),
      ]),
    );
  }
}

void main() {
  final catalog = demoCatalog();
  CatalogBrand brand(String name) =>
      catalog.brands.firstWhere((b) => b.name == name);

  group('the data every hub sends', () {
    test('every brand has its lines, one short line each', () {
      for (final b in catalog.brands) {
        final ready = b.ready;
        expect(ready, isNotNull, reason: '${b.name} has no ready lines');
        expect(ready!.steps, isNotEmpty, reason: b.name);
        expect(ready.steps.length, lessThanOrEqualTo(6), reason: b.name);
        for (final s in ready.steps) {
          expect(
            s.split(' ').length,
            lessThanOrEqualTo(9),
            reason: '${b.name}: $s',
          );
          expect(s, isNot(matches('[;()!]')), reason: '${b.name}: $s');
        }
      }
    });

    test('Popular is 25 brands, Reolink and Tapo first', () {
      final popular = [
        for (final b in catalog.brands)
          if (b.popular != null) b,
      ]..sort((a, b) => a.popular!.compareTo(b.popular!));
      expect(popular.length, 25);
      expect(popular.first.name, 'Reolink');
      expect(popular[1].name, 'TP-Link Tapo');
    });

    test('Tapo names both menu paths', () {
      final steps = brand('TP-Link Tapo').ready!.steps.join('\n');
      expect(steps, contains('Third-Party Services'));
      expect(steps, contains('Tapo Lab'));
      expect(steps, contains('Camera Account'));
    });

    test("Tapo's steps are short enough for one line on a phone", () {
      // About 37 characters fit beside the number at 390 px (the golden
      // `add_camera_ready` shows it).
      for (final step in brand('TP-Link Tapo').ready!.steps) {
        expect(step.length, lessThanOrEqualTo(34), reason: step);
      }
    });

    test('a link shows only for a high or medium page with an address', () {
      Uri? guide(GuideConfidence c, String? url) =>
          CatalogReady(steps: const ['x'], url: url, confidence: c).guide;
      const page = 'https://example.com/help';
      expect(guide(GuideConfidence.high, page), Uri.parse(page));
      expect(guide(GuideConfidence.medium, page), Uri.parse(page));
      expect(guide(GuideConfidence.low, page), isNull);
      expect(guide(GuideConfidence.high, ''), isNull);
      expect(guide(GuideConfidence.high, null), isNull);
      expect(guide(GuideConfidence.high, 'http://example.com'), isNull);
      expect(guide(GuideConfidence.high, 'javascript:alert(1)'), isNull);
    });

    test('Tapo (high) links, Imou (low) and Amcrest (no page) do not', () {
      expect(brand('TP-Link Tapo').ready!.guide, isNotNull);
      expect(
        brand('Imou').ready!.url,
        isNull,
        reason: 'a low match: no page sent',
      );
      expect(brand('Imou').ready!.guide, isNull);
      expect(brand('Amcrest').ready!.guide, isNull);
    });

    test('no low match carries a page', () {
      final low = [
        for (final b in catalog.brands)
          if (b.ready!.confidence == GuideConfidence.low) b,
      ];
      expect(low.length, greaterThan(30));
      for (final b in low) {
        expect(b.ready!.url, isNull, reason: b.name);
      }
    });

    test('the DTO keeps the lines through JSON', () {
      expect(CatalogResponse.fromJson(catalog.toJson()), catalog);
    });
  });

  group('the screens', () {
    late List<Uri> opened;
    setUp(() {
      opened = [];
      Links.opener = (uri) async {
        opened.add(uri);
        return true;
      };
      TestWidgetsFlutterBinding.instance.platformDispatcher.views.first
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
    });
    tearDown(() {
      TestWidgetsFlutterBinding.instance.platformDispatcher.views.first.reset();
    });

    Future<AddCameraCubit> pump(
      WidgetTester tester, {
      FakeHubRepository? hub,
    }) async {
      final c = AddCameraCubit(hub ?? fakeHub());
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const AddCameraView())),
      );
      await tester.runAsync(c.other);
      await tester.pumpAndSettle();
      return c;
    }

    Future<void> tapBrand(WidgetTester tester, String name) async {
      final row = find.byKey(Key(brandKey(name)));
      await tester.ensureVisible(row);
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
    }

    testWidgets('Popular first, then A to Z without the popular ones', (
      tester,
    ) async {
      await pump(tester);
      expect(find.byKey(const Key('add.brandsPopular')), findsOneWidget);
      expect(find.text('Popular'), findsOneWidget);
      double top(Finder f) => tester.getTopLeft(f).dy;
      final heading = top(find.text('Popular'));
      final reolink = top(find.byKey(Key(brandKey('Reolink'))));
      final tapo = top(find.byKey(Key(brandKey('TP-Link Tapo'))));
      expect(heading, lessThan(reolink));
      expect(reolink, lessThan(tapo));
      await tester.scrollUntilVisible(
        find.byKey(Key(brandKey('ACTi'))),
        400,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('A to Z'), findsOneWidget);
      expect(
        top(find.text('A to Z')),
        lessThan(top(find.byKey(Key(brandKey('ACTi'))))),
      );
    });

    testWidgets('a search is one list, with no headers', (tester) async {
      await pump(tester);
      await tester.enterText(find.byKey(const Key('add.brandSearch')), 'hik');
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.brandsPopular')), findsNothing);
      expect(find.text('A to Z'), findsNothing);
      expect(find.byKey(Key(brandKey('Hikvision'))), findsOneWidget);
    });

    testWidgets('Tapo: its steps, its page, then "It\'s ready"', (
      tester,
    ) async {
      final c = await pump(tester);
      await tapBrand(tester, 'TP-Link Tapo');
      expect(find.text('Get it ready'), findsOneWidget);
      expect(find.byKey(const Key('add.ready.brand')), findsOneWidget);
      final steps = brand('TP-Link Tapo').ready!.steps;
      for (var i = 0; i < steps.length; i++) {
        expect(find.byKey(Key('add.ready.step.${i + 1}')), findsOneWidget);
        expect(find.text(steps[i]), findsOneWidget);
      }
      expect(find.text('Open guide'), findsOneWidget);
      expect(c.state.step, AddStep.brands, reason: 'the form waits');

      await tester.tap(find.byKey(const Key('add.ready.guide')));
      await tester.pumpAndSettle();
      expect(opened, [Uri.parse(brand('TP-Link Tapo').ready!.url!)]);
      expect(
        find.byKey(const Key('add.ready.done')),
        findsOneWidget,
        reason: 'the sheet stays while the page is open',
      );

      await tester.tap(find.byKey(const Key('add.ready.done')));
      await tester.pumpAndSettle();
      expect(c.state.step, AddStep.lines, reason: 'Tapo has four lines');
    });

    testWidgets('a low-confidence brand has its steps and no link', (
      tester,
    ) async {
      await pump(tester);
      await tapBrand(tester, 'Imou');
      expect(find.text('Get it ready'), findsOneWidget);
      expect(find.byKey(const Key('add.ready.step.1')), findsOneWidget);
      expect(find.byKey(const Key('add.ready.guide')), findsNothing);
      expect(find.text("It's ready"), findsOneWidget);
    });

    testWidgets('a brand with no page on file has no link either', (
      tester,
    ) async {
      await pump(tester);
      await tapBrand(tester, 'Amcrest');
      expect(find.byKey(const Key('add.ready.step.1')), findsOneWidget);
      expect(find.byKey(const Key('add.ready.guide')), findsNothing);
    });

    testWidgets('Reolink: Camstead does it, nothing to open', (tester) async {
      final c = await pump(tester);
      await tapBrand(tester, 'Reolink');
      expect(find.text('Camstead does the setup'), findsOneWidget);
      expect(find.byKey(const Key('add.ready.guide')), findsNothing);
      expect(find.text("It's ready"), findsNothing);
      await tester.tap(find.byKey(const Key('add.ready.done')));
      await tester.pumpAndSettle();
      expect(c.state.step, AddStep.choose, reason: 'Reolink has its own step');
    });

    testWidgets('closing the sheet leaves the list as it was', (tester) async {
      final c = await pump(tester);
      await tapBrand(tester, 'TP-Link Tapo');
      expect(find.byKey(const Key('add.ready.done')), findsOneWidget);
      await tester.tapAt(const Offset(10, 10));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('add.ready.done')), findsNothing);
      expect(c.state.step, AddStep.brands);
    });

    testWidgets('a hub with no lines goes straight to the form', (
      tester,
    ) async {
      final c = await pump(tester, hub: _NoReady());
      await tapBrand(tester, 'TP-Link Tapo');
      expect(find.byKey(const Key('add.ready.done')), findsNothing);
      expect(c.state.step, AddStep.lines);
    });

    testWidgets('a page that will not open says so', (tester) async {
      Links.opener = (uri) async => false;
      await pump(tester);
      await tapBrand(tester, 'TP-Link Tapo');
      await tester.tap(find.byKey(const Key('add.ready.guide')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 200));
      expect(find.text("Couldn't open the page"), findsOneWidget);
    });
  });
}
