import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/home_away_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/home_away_screen.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

const _zone = 'America/New_York';

void main() {
  late LocalPrefs prefs;
  late PresenceReporter reporter;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    reporter = PresenceReporter(sessions: GetIt.I<HubSessions>(), prefs: prefs);
  });
  tearDown(() => GetIt.I.reset());

  HomeAwayCubit cubit(FakeHubRepository hub) =>
      HomeAwayCubit(hub, reporter: reporter, timeZone: () async => _zone);

  group('HomeAwayCubit', () {
    blocTest<HomeAwayCubit, HomeAwayState>(
      'loads the automation, the mode and who shares',
      build: () => cubit(fakeHub()),
      act: (c) => c.load(),
      verify: (c) {
        final s = c.state;
        expect(s.loading, isFalse);
        expect(s.automation?.presence, isTrue);
        expect(s.automation?.schedule, hasLength(2));
        expect(s.mode?.mode, HubMode.home);
        expect(s.sharers.map((d) => d.name), ["Sam's iPhone"]);
        expect(s.sharing, isFalse);
        expect(s.phoneTimeZone, _zone);
      },
    );

    test('sharing this phone joins the household', () async {
      final hub = fakeHub();
      final c = cubit(hub);
      await c.load();
      await c.setSharing(value: true);
      expect(c.state.sharing, isTrue);
      expect(reporter.sharing(hub.hubId), isTrue);
      expect(c.state.sharers.first.current, isTrue, reason: 'this phone first');
      expect(c.state.sharers.first.presence?.home, isTrue);
      expect(c.state.mode?.mode, HubMode.home);

      // Sam is out: when this phone stops sharing, everyone has left.
      await c.setSharing(value: false);
      await pumpEventQueue();
      expect(c.state.sharing, isFalse);
      expect(c.state.sharers.map((d) => d.name), ["Sam's iPhone"]);
      expect(c.state.mode?.mode, HubMode.away);
      expect(c.state.mode?.changedBy, 'Everyone left');
      await c.close();
    });

    test('location follows sharing', () async {
      final hub = fakeHub();
      final c = cubit(hub);
      await c.load();
      expect(c.state.location, isFalse);
      await c.setSharing(value: true);
      await c.setLocation(value: true);
      expect(c.state.location, isTrue);
      expect(reporter.usesLocation(hub.hubId), isTrue);
      await c.setSharing(value: false);
      expect(c.state.location, isFalse, reason: 'no geofence without sharing');
      await c.close();
    });

    test('a first rule on a hub still in UTC takes the phone zone', () async {
      final hub = fakeHub();
      await hub.setAutomation(const ModeAutomation());
      final c = cubit(hub);
      await c.load();
      const rule = ScheduleRule(
        days: [Weekday.sat, Weekday.sun],
        start: '10:00',
        end: '12:00',
        mode: HubMode.away,
      );
      await c.saveRule(rule);
      expect(c.state.automation?.schedule, [rule]);
      expect(c.state.automation?.timeZone, _zone);
      expect(c.state.effect, HomeAwayEffect.saved);
      expect((await hub.automation()).valueOrNull?.schedule, [rule]);

      await c.saveRule(rule.copyWith(mode: HubMode.home), index: 0);
      expect(c.state.automation?.schedule.single.mode, HubMode.home);
      await c.deleteRule(0);
      expect(c.state.automation?.schedule, isEmpty);
      await c.close();
    });

    test('the zone changes only when asked', () async {
      final c = cubit(fakeHub());
      await c.load();
      expect(c.state.automation?.timeZone, 'Europe/Lisbon');
      await c.saveRule(
        const ScheduleRule(
          days: [Weekday.mon],
          start: '01:00',
          end: '02:00',
          mode: HubMode.away,
        ),
      );
      expect(c.state.automation?.timeZone, 'Europe/Lisbon');
      await c.usePhoneTimeZone();
      expect(c.state.automation?.timeZone, _zone);
      await c.close();
    });

    blocTest<HomeAwayCubit, HomeAwayState>(
      'a member cannot change the automation: it is put back',
      build: () => cubit(fakeHub(role: HubRole.member)),
      act: (c) async {
        await c.load();
        await c.setHousehold(value: false);
      },
      verify: (c) {
        expect(c.state.automation?.presence, isTrue);
        expect(c.state.effect, HomeAwayEffect.failed);
        expect(c.state.busy, isFalse);
      },
    );
  });

  group('schedule labels', () {
    setUpAll(() => initializeDateFormatting('en'));
    final l = lookupAppLocalizations(const Locale('en'));
    String days(List<Weekday> d) => daysLabel(l, d, 'en');

    test('days', () {
      expect(days(Weekday.values), 'Every day');
      expect(days(Weekday.values.take(5).toList()), 'Weekdays');
      expect(days([Weekday.sun, Weekday.sat]), 'Weekends');
      expect(days([Weekday.mon, Weekday.tue, Weekday.wed]), 'Mon to Wed');
      expect(days([Weekday.fri, Weekday.mon, Weekday.wed]), 'Mon, Wed, Fri');
    });

    test('hours, past midnight too', () {
      const day = ScheduleRule(
        days: [Weekday.mon],
        start: '09:00',
        end: '17:30',
        mode: HubMode.away,
      );
      expect(timeRangeLabel(l, day, 'en'), '9:00 AM to 5:30 PM');
      expect(
        timeRangeLabel(l, day.copyWith(start: '23:00', end: '07:00'), 'en'),
        '11:00 PM to 7:00 AM next day',
      );
      expect(formatHm(parseHm('07:05')), '07:05');
    });
  });

  group('screen', () {
    late ThemeCubit themes;
    setUp(() async => themes = await themeCubit(prefs));
    tearDown(() => themes.close());

    Future<void> frames(WidgetTester t, [int n = 10]) async {
      for (var i = 0; i < n; i++) {
        await t.pump(const Duration(milliseconds: 100));
      }
    }

    testWidgets('shares this phone and adds a rule', (tester) async {
      tester.view
        ..physicalSize = const Size(1170, 4000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final hub = fakeHub();
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = cubit(hub);
              unawaited(c.load());
              return c;
            },
            child: const HomeAwayView(),
          ),
          providers: [BlocProvider<ThemeCubit>.value(value: themes)],
        ),
      );
      await frames(tester);
      expect(find.text('Right now'), findsOneWidget);
      expect(find.byKey(const Key('homeAway.rule.1')), findsOneWidget);
      expect(find.text('Weekdays · 9:00 AM to 5:30 PM'), findsOneWidget);

      await tester.tap(find.byKey(const Key('homeAway.share')));
      await frames(tester);
      expect(find.text('Pixel 9 · This device'), findsOneWidget);

      await tester.tap(find.byKey(const Key('homeAway.addRule')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('rule.mode.home')));
      await tester.tap(find.byKey(const Key('rule.day.sat')));
      await tester.tap(find.byKey(const Key('rule.day.sun')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('rule.save')));
      await frames(tester, 15);
      expect(find.byKey(const Key('homeAway.rule.2')), findsOneWidget);
      expect(find.text('Every day · 9:00 AM to 5:00 PM'), findsOneWidget);
      expect((await hub.automation()).valueOrNull?.schedule, hasLength(3));

      // Editing offers delete.
      await tester.tap(find.byKey(const Key('homeAway.rule.2')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('rule.delete')));
      await frames(tester, 15);
      expect(find.byKey(const Key('homeAway.rule.2')), findsNothing);
    });

    testWidgets('members see the settings but cannot change them', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 4000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = cubit(fakeHub(role: HubRole.member));
              unawaited(c.load());
              return c;
            },
            child: const HomeAwayView(),
          ),
          providers: [BlocProvider<ThemeCubit>.value(value: themes)],
        ),
      );
      await frames(tester);
      expect(find.text('Only owners and admins change these'), findsOneWidget);
      expect(find.byKey(const Key('homeAway.addRule')), findsNothing);
      final household = tester.widget<Switch>(
        find.descendant(
          of: find.byKey(const Key('homeAway.household')),
          matching: find.byType(Switch),
        ),
      );
      expect(household.onChanged, isNull);
      unawaited(tester.binding.delayed(Duration.zero));
    });

    testWidgets('Notice when I leave explains itself before asking Android', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 4000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      late HomeAwayCubit c;
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              c = cubit(fakeHub());
              unawaited(c.load());
              return c;
            },
            child: const HomeAwayView(),
          ),
          providers: [BlocProvider<ThemeCubit>.value(value: themes)],
        ),
      );
      await frames(tester);
      await tester.tap(find.byKey(const Key('homeAway.share')));
      await frames(tester);

      // Not now: nothing asked, still off.
      await tester.tap(find.byKey(const Key('homeAway.location')));
      await frames(tester);
      expect(find.byKey(const Key('location.disclosure')), findsOneWidget);
      expect(
        find.textContaining('even when the app is closed or not in use'),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('location.notNow')));
      await frames(tester);
      expect(find.byKey(const Key('location.disclosure')), findsNothing);
      expect(c.state.location, isFalse);

      // Continue: on (the demo hub needs no Android prompt).
      await tester.tap(find.byKey(const Key('homeAway.location')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('location.continue')));
      await frames(tester);
      expect(c.state.location, isTrue);

      // Turning it off asks nothing.
      await tester.tap(find.byKey(const Key('homeAway.location')));
      await frames(tester);
      expect(find.byKey(const Key('location.disclosure')), findsNothing);
      expect(c.state.location, isFalse);
    });
  });
}
