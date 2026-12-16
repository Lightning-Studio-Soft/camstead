import 'dart:async';
import 'dart:io';

import 'package:alchemist/alchemist.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/shell_scaffold.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

/// The three themes every golden is rendered in (AGENTS.md DoD): default
/// light, default dark, and a warm one with rounder corners.
const goldenThemes = <ThemeSpec>[
  BuiltinPalettes.lagoon,
  BuiltinPalettes.lagoonNight,
  BuiltinPalettes.sunrise,
];

/// Default and 200 % text.
const goldenTextScales = <double>[1, 2];

/// The size a scenario really has: the golden canvas is far wider than the
/// phone each scenario draws, and layouts read `MediaQuery.size`.
Size scenarioSize(BuildContext context, BoxConstraints box) {
  final screen = MediaQuery.sizeOf(context);
  return Size(
    box.hasBoundedWidth ? box.maxWidth : screen.width,
    box.hasBoundedHeight ? box.maxHeight : screen.height,
  );
}

const _delegates = <LocalizationsDelegate<Object>>[
  AppLocalizations.delegate,
  GlobalMaterialLocalizations.delegate,
  GlobalWidgetsLocalizations.delegate,
  GlobalCupertinoLocalizations.delegate,
];

/// A full MaterialApp for widget tests of one screen.
Widget themedApp(
  Widget child, {
  ThemeSpec spec = BuiltinPalettes.lagoon,
  Appearance appearance = const Appearance(),
  List<BlocProvider> providers = const [],
}) {
  final app = MaterialApp(
    debugShowCheckedModeBanner: false,
    theme: ThemeEngine.build(spec, appearance),
    localizationsDelegates: _delegates,
    supportedLocales: AppLocalizations.supportedLocales,
    home: child,
  );
  return providers.isEmpty
      ? app
      : MultiBlocProvider(providers: providers, child: app);
}

/// [themedApp] on a router, for screens that hand a result back with
/// `context.pop`.
Widget themedRouterApp(
  GoRouter router, {
  ThemeSpec spec = BuiltinPalettes.lagoon,
  Appearance appearance = const Appearance(),
}) => MaterialApp.router(
  debugShowCheckedModeBanner: false,
  theme: ThemeEngine.build(spec, appearance),
  localizationsDelegates: _delegates,
  supportedLocales: AppLocalizations.supportedLocales,
  routerConfig: router,
);

/// A phone-sized screen in [spec] at [scale] (MaterialApp for Overlay,
/// Navigator, Hero).
Widget phone(
  Widget child, {
  required ThemeSpec spec,
  required double scale,
  List<BlocProvider> providers = const [],
  Size size = const Size(390, 844),
  Appearance appearance = const Appearance(),
}) {
  final app = MaterialApp(
    debugShowCheckedModeBanner: false,
    theme: ThemeEngine.build(spec, appearance),
    localizationsDelegates: _delegates,
    supportedLocales: AppLocalizations.supportedLocales,
    home: LayoutBuilder(
      builder: (context, box) => MediaQuery(
        data: MediaQuery.of(context).copyWith(
          textScaler: TextScaler.linear(scale),
          size: scenarioSize(context, box),
          padding: const EdgeInsets.only(top: 24),
        ),
        child: child,
      ),
    ),
  );
  return SizedBox(
    width: size.width,
    height: size.height,
    child: providers.isEmpty
        ? app
        : MultiBlocProvider(providers: providers, child: app),
  );
}

/// Goldens render on Linux only (test/flutter_test_config.dart): on
/// Windows and macOS alchemist has no variant to run, and its testWidgets
/// failed to load the whole file. There each golden is one skipped test.
bool skipOffLinux(String name) {
  if (Platform.isLinux) return false;
  test(name, () {}, skip: 'goldens render on Linux only');
  return true;
}

/// One golden file per screen: every theme × text scale.
void screenGolden(
  String name,
  Widget Function(ThemeSpec spec, double scale) build, {
  PumpAction? pump,
}) {
  if (skipOffLinux(name)) return;
  unawaited(
    goldenTest(
      name,
      fileName: name.replaceAll(' ', '_'),
      pumpBeforeTest: pump ?? precacheImages,
      builder: () => GoldenTestGroup(
        columns: 3,
        children: [
          for (final scale in goldenTextScales)
            for (final spec in goldenThemes)
              GoldenTestScenario(
                name: '${spec.id} ${scale}x',
                child: build(spec, scale),
              ),
        ],
      ),
    ),
  );
}

/// A tablet or desktop window (ADR 0108).
typedef WideScenario = ({String name, ThemeSpec spec, double scale, Size size});

/// The wide goldens' three windows: together every theme and both text
/// scales (AGENTS.md DoD), each at a size the layout changes at.
const wideScenarios = <WideScenario>[
  (
    name: 'tablet landscape',
    spec: BuiltinPalettes.lagoon,
    scale: 1,
    size: Size(1180, 820),
  ),
  (
    name: 'tablet portrait',
    spec: BuiltinPalettes.lagoonNight,
    scale: 2,
    size: Size(820, 1180),
  ),
  (
    name: 'desktop',
    spec: BuiltinPalettes.sunrise,
    scale: 1,
    size: Size(1440, 900),
  ),
];

/// [child] in a window of [size]: inside the tabs on tab [tab] (the rail,
/// as the shell draws it), or a page of its own when [tab] is null.
Widget wide(
  Widget child, {
  required ThemeSpec spec,
  required double scale,
  required Size size,
  int? tab,
  List<BlocProvider> providers = const [],
  Appearance appearance = const Appearance(),
}) => phone(
  tab == null
      ? child
      : CsTabsScaffold(index: tab, onSelect: (_) {}, body: child),
  spec: spec,
  scale: scale,
  size: size,
  providers: providers,
  appearance: appearance,
);

/// One golden file per screen on wide windows ([wideScenarios]), named
/// `wide_<name>`. Phones keep their [screenGolden]s.
void wideGolden(
  String name,
  Widget Function(WideScenario w) build, {
  PumpAction? pump,
}) {
  if (skipOffLinux('wide $name')) return;
  unawaited(
    goldenTest(
      'wide $name',
      fileName: 'wide_${name.replaceAll(' ', '_')}',
      pumpBeforeTest: pump ?? precacheImages,
      builder: () => GoldenTestGroup(
        columns: 3,
        children: [
          for (final w in wideScenarios)
            GoldenTestScenario(
              name: '${w.name} ${w.spec.id} ${w.scale}x',
              child: build(w),
            ),
        ],
      ),
    ),
  );
}

/// Decodes every image on screen, then pumps [frames] frames: for screens
/// with an endless animation (shimmer) that can't settle.
PumpAction precacheThenPump(int frames) => (tester) async {
  await tester.runAsync(() async {
    await Future.wait([
      for (final element in find.byType(Image).evaluate())
        precacheImage((element.widget as Image).image, element),
    ]);
  });
  for (var i = 0; i < frames; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
};

/// A computer's windows (ADR 0109): every theme and both text scales, at
/// the default window (1280 by 800) and a larger screen.
const desktopScenarios = <WideScenario>[
  (
    name: 'window',
    spec: BuiltinPalettes.lagoon,
    scale: 1,
    size: Size(1280, 800),
  ),
  (
    name: 'window',
    spec: BuiltinPalettes.lagoonNight,
    scale: 2,
    size: Size(1280, 800),
  ),
  (
    name: 'screen',
    spec: BuiltinPalettes.sunrise,
    scale: 1,
    size: Size(1440, 900),
  ),
];

/// One golden file for a screen where a computer differs from a phone
/// (ADR 0109), named `desktop_<name>`, drawn as on [os] (no plugins).
void desktopGolden(
  String name,
  Widget Function(WideScenario w) build, {
  AppOs os = AppOs.linux,
  PumpAction? pump,
}) {
  if (skipOffLinux('desktop $name')) return;
  group('on ${os.name}', () {
    late VoidCallback reset;
    setUp(
      () => reset = PlatformCaps.debugOverride(PlatformCaps(os, native: false)),
    );
    tearDown(() => reset());
    unawaited(
      goldenTest(
        'desktop $name',
        fileName: 'desktop_${name.replaceAll(' ', '_')}',
        pumpBeforeTest: pump ?? precacheImages,
        builder: () => GoldenTestGroup(
          columns: 3,
          children: [
            for (final w in desktopScenarios)
              GoldenTestScenario(
                name: '${os.name} ${w.name} ${w.spec.id} ${w.scale}x',
                child: build(w),
              ),
          ],
        ),
      ),
    );
  });
}
