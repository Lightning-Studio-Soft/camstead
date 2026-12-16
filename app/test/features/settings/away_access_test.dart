import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/away_access_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/away_access_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

/// A hub whose cloud setting the test controls.
class CloudHub extends FakeHubRepository {
  CloudHub(this.current) : super(clock: testClock, bundle: DiskBundle());

  CloudSettings current;
  final saved = <CloudRequest>[];
  AppFailure? refuse;

  @override
  Future<Result<CloudSettings>> cloudSettings() async => Ok(current);

  @override
  Future<Result<CloudSettings>> setCloud(CloudRequest request) async {
    if (refuse case final f?) return Err(f);
    saved.add(request);
    current = CloudSettings(
      mode: request.mode,
      url: request.url,
      chosen: true,
      locked: false,
      status: CloudStatus.connecting,
    );
    return Ok(current);
  }
}

const fresh = CloudSettings(
  mode: CloudMode.off,
  chosen: false,
  locked: false,
  status: CloudStatus.off,
);

void main() {
  group('AwayAccessCubit', () {
    blocTest<AwayAccessCubit, AwayAccessState>(
      'a fresh hub preselects Camstead cloud',
      build: () => AwayAccessCubit(CloudHub(fresh)),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.mode, CloudMode.camstead);
        expect(c.state.canSave, isTrue);
      },
    );

    blocTest<AwayAccessCubit, AwayAccessState>(
      'a chosen hub shows its choice',
      build: () => AwayAccessCubit(
        CloudHub(
          const CloudSettings(
            mode: CloudMode.custom,
            url: 'https://helper.example.net',
            chosen: true,
            locked: false,
            status: CloudStatus.online,
          ),
        ),
      ),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.mode, CloudMode.custom);
        expect(c.state.url, 'https://helper.example.net');
      },
    );

    test('your own helper needs an address; saving sends it', () async {
      final hub = CloudHub(fresh);
      final c = AwayAccessCubit(hub);
      await c.load();
      c.choose(CloudMode.custom);
      expect(c.state.canSave, isFalse);
      c.setUrl(' https://helper.example.net ');
      expect(c.state.canSave, isTrue);
      expect(await c.save(), isTrue);
      expect(
        hub.saved.single,
        const CloudRequest(
          mode: CloudMode.custom,
          url: 'https://helper.example.net',
        ),
      );
      expect(c.state.effect, AwayAccessEffect.saved);
      c.choose(CloudMode.off);
      expect(await c.save(), isTrue);
      expect(hub.saved.last, const CloudRequest(mode: CloudMode.off));
      await c.close();
    });

    test('set on the hub: nothing changes', () async {
      final hub = CloudHub(
        const CloudSettings(
          mode: CloudMode.off,
          chosen: true,
          locked: true,
          status: CloudStatus.off,
        ),
      );
      final c = AwayAccessCubit(hub);
      await c.load();
      c.choose(CloudMode.camstead);
      expect(c.state.mode, CloudMode.off);
      expect(c.state.canSave, isFalse);
      expect(await c.save(), isFalse);
      expect(hub.saved, isEmpty);
      await c.close();
    });

    test('a refusal is reported', () async {
      final hub = CloudHub(fresh)
        ..refuse = const AppFailure(FailureKind.offline);
      final c = AwayAccessCubit(hub);
      await c.load();
      expect(await c.save(), isFalse);
      expect(c.state.effect, AwayAccessEffect.failed);
      expect(c.state.saving, isFalse);
      await c.close();
    });
  });

  group('AwayAccessView', () {
    late ThemeCubit themes;

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      final prefs = await LocalPrefs.open();
      await registerScreenDeps(prefs: prefs);
      themes = await themeCubit(prefs);
    });
    tearDown(() async {
      await themes.close();
      await GetIt.I.reset();
    });

    Future<CloudHub> show(WidgetTester tester, CloudSettings s) async {
      final hub = CloudHub(s);
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = AwayAccessCubit(hub);
              unawaited(c.load());
              return c;
            },
            child: const AwayAccessView(),
          ),
          providers: [BlocProvider<ThemeCubit>.value(value: themes)],
        ),
      );
      await tester.pumpAndSettle();
      return hub;
    }

    bool checked(WidgetTester tester, String key) => find
        .descendant(
          of: find.byKey(Key(key)),
          matching: find.byIcon(CsIconsFill.checkCircle),
        )
        .evaluate()
        .isNotEmpty;

    testWidgets('choose home only, save, see it on the hub', (tester) async {
      final hub = await show(tester, fresh);
      expect(checked(tester, 'away.camstead'), isTrue);
      await tester.tap(find.byKey(const Key('away.off')));
      await tester.pumpAndSettle();
      expect(checked(tester, 'away.off'), isTrue);
      expect(checked(tester, 'away.camstead'), isFalse);
      await tester.tap(find.byKey(const Key('away.save')));
      await tester.pumpAndSettle();
      expect(hub.saved.single.mode, CloudMode.off);
    });

    const reaching = CloudSettings(
      mode: CloudMode.camstead,
      chosen: true,
      locked: false,
      status: CloudStatus.online,
    );

    testWidgets('Home only asks first; confirmed, it is saved', (tester) async {
      final hub = await show(tester, reaching);
      expect(checked(tester, 'away.camstead'), isTrue);
      await tester.tap(find.byKey(const Key('away.off')));
      await tester.pumpAndSettle();
      expect(find.text('Turn off away access?'), findsOneWidget);
      expect(
        find.text("Watching and alerts stop when you're out"),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('away.offConfirm')));
      await tester.pumpAndSettle();
      expect(checked(tester, 'away.off'), isTrue);
      await tester.tap(find.byKey(const Key('away.save')));
      await tester.pumpAndSettle();
      expect(hub.saved.single.mode, CloudMode.off);
    });

    testWidgets('Cancel keeps the choice', (tester) async {
      final hub = await show(tester, reaching);
      await tester.tap(find.byKey(const Key('away.off')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(find.text('Turn off away access?'), findsNothing);
      expect(checked(tester, 'away.camstead'), isTrue);
      expect(checked(tester, 'away.off'), isFalse);
      expect(hub.saved, isEmpty);
      // The other choices never ask.
      await tester.tap(find.byKey(const Key('away.camstead')));
      await tester.pumpAndSettle();
      expect(find.text('Turn off away access?'), findsNothing);
    });

    testWidgets('a hub already Home only is not asked', (tester) async {
      await show(
        tester,
        const CloudSettings(
          mode: CloudMode.off,
          chosen: true,
          locked: false,
          status: CloudStatus.off,
        ),
      );
      await tester.tap(find.byKey(const Key('away.camstead')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('away.off')));
      await tester.pumpAndSettle();
      expect(find.text('Turn off away access?'), findsNothing);
      expect(checked(tester, 'away.off'), isTrue);
    });

    testWidgets('your own helper asks for its address', (tester) async {
      final hub = await show(tester, fresh);
      await tester.tap(find.byKey(const Key('away.custom')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('away.urlField')),
        'https://helper.example.net',
      );
      await tester.tap(find.byKey(const Key('away.urlDone')));
      await tester.pumpAndSettle();
      expect(checked(tester, 'away.custom'), isTrue);
      expect(find.text('helper.example.net'), findsOneWidget);
      await tester.tap(find.byKey(const Key('away.save')));
      await tester.pumpAndSettle();
      expect(hub.saved.single.url, 'https://helper.example.net');
      expect(find.text('Connecting…'), findsOneWidget);
    });

    testWidgets('set on the hub: the choices are off', (tester) async {
      final hub = await show(
        tester,
        const CloudSettings(
          mode: CloudMode.custom,
          url: 'http://127.0.0.1:8787',
          chosen: true,
          locked: true,
          status: CloudStatus.online,
        ),
      );
      expect(find.text('Set on the hub.'), findsOneWidget);
      await tester.tap(
        find.byKey(const Key('away.camstead')),
        warnIfMissed: false,
      );
      await tester.pumpAndSettle();
      expect(checked(tester, 'away.custom'), isTrue);
      final save = tester.widget<CsButton>(find.byKey(const Key('away.save')));
      expect(save.onPressed, isNull);
      expect(hub.saved, isEmpty);
    });
  });
}
