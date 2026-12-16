import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_status.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/widgets/hub_status.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart' show fakeB64;
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

/// A paired hub whose link, route and away setting a test sets.
class StatusHub extends FakeHubRepository {
  StatusHub({
    HubLink link = HubLink.online,
    this.reach = HubRoute.lan,
    this.away = CloudMode.camstead,
    super.role,
  }) : _link = link,
       super(clock: testClock, bundle: DiskBundle());

  HubLink _link;
  HubRoute reach;
  CloudMode away;
  int nudges = 0;

  @override
  bool get isDemo => false;

  @override
  HubLink get link => _link;
  set link(HubLink l) {
    _link = l;
    push(LinkChanged(l));
  }

  @override
  HubRoute get route => reach;

  @override
  void nudge() => nudges++;

  @override
  Future<Result<CloudSettings>> cloudSettings() async => Ok(
    CloudSettings(
      mode: away,
      chosen: true,
      locked: false,
      status: CloudStatus.online,
    ),
  );
}

final paired = PairedHub(
  id: 'home-hub',
  name: 'Lake house',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

/// The connection status (ADR 0121): Settings' Hub row, Settings → Hub's
/// first row, the Cameras pill and their sheet.
void main() {
  late ThemeCubit themes;
  late StatusHub hub;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    hub = StatusHub();
    await registerScreenDeps(prefs: prefs, openHub: (_) => hub);
    themes = await themeCubit(prefs);
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  Widget app(Widget child) => themedApp(
    child,
    providers: [BlocProvider<ThemeCubit>.value(value: themes)],
  );

  CsRow row(WidgetTester t, String key) =>
      t.widget<CsRow>(find.byKey(Key(key)));

  testWidgets('Settings: the Hub row has the dot, the status and the name', (
    tester,
  ) async {
    await GetIt.I<HubSessions>().addPaired(paired, 'token');
    await tester.pumpWidget(app(const SettingsScreen()));
    await frames(tester);
    expect(row(tester, 'settings.hub').value, 'At home');
    expect(row(tester, 'settings.hub').subtitle, 'Lake house');
    final dot = row(tester, 'settings.hub').valueLeading;
    expect(dot, isA<HubStatusDot>());
    expect((dot! as HubStatusDot).reach, HubReach.home);

    hub
      ..reach = HubRoute.relay
      ..link = HubLink.connecting;
    await tester.pump();
    expect(row(tester, 'settings.hub').value, 'Connecting');
    hub.link = HubLink.online;
    await tester.pump();
    expect(row(tester, 'settings.hub').value, 'Away');
    hub.link = HubLink.offline;
    await tester.pump();
    expect(row(tester, 'settings.hub').value, "Can't reach");
    hub.link = HubLink.unauthorized;
    await tester.pump();
    expect(row(tester, 'settings.hub').value, 'Signed out');
  });

  testWidgets('Settings: the demo says Demo, no status', (tester) async {
    await tester.pumpWidget(app(const SettingsScreen()));
    await frames(tester);
    expect(row(tester, 'settings.hub').valueLeading, isNull);
    expect(row(tester, 'settings.hub').value, isNot("Can't reach"));
  });

  testWidgets("Settings → Hub's first row: Can't reach hub, last seen; the "
      'sheet says Home only and what to do', (tester) async {
    hub
      ..lastSeen = testNow.subtract(const Duration(minutes: 5))
      ..away = CloudMode.off
      ..link = HubLink.offline;
    await tester.pumpWidget(
      app(
        Scaffold(
          body: ListView(children: [HubStatusRow(hub: hub)]),
        ),
      ),
    );
    await frames(tester);
    expect(row(tester, 'hub.status').title, "Can't reach hub");
    expect(row(tester, 'hub.status').subtitle, 'Last seen 5 min ago');

    await tester.tap(find.byKey(const Key('hub.status')));
    await frames(tester);
    expect(find.byKey(const Key('hub.statusSheet')), findsOneWidget);
    expect(find.text('Last seen 5 min ago'), findsNWidgets(2));
    expect(find.text('Your hub is set to Home only'), findsOneWidget);
    expect(find.text('Change this on your home Wi-Fi'), findsOneWidget);

    await tester.tap(find.byKey(const Key('hub.statusRetry')));
    await frames(tester);
    expect(hub.nudges, 1);

    // It answers again while the sheet is open: the sheet follows.
    hub.link = HubLink.online;
    await frames(tester);
    expect(find.text('Connected at home'), findsNWidgets(2));
    expect(find.byKey(const Key('hub.statusRetry')), findsNothing);
  });

  testWidgets('the row and the sheet say how it is connected', (tester) async {
    hub
      ..reach = HubRoute.vpn
      ..link = HubLink.online;
    await tester.pumpWidget(
      app(
        Scaffold(
          body: ListView(children: [HubStatusRow(hub: hub)]),
        ),
      ),
    );
    await frames(tester);
    expect(row(tester, 'hub.status').title, 'Connected through VPN');
    expect(row(tester, 'hub.status').subtitle, 'Through your private network');
  });

  testWidgets('the pill: nothing at home, quiet away, taps for the sheet', (
    tester,
  ) async {
    var taps = 0;
    Future<void> pill(HubStatus? s) async {
      await tester.pumpWidget(
        app(
          Scaffold(
            body: Center(
              child: HubStatusPill(status: s, onTap: () => taps++),
            ),
          ),
        ),
      );
      await frames(tester);
    }

    await pill(const HubStatus(HubReach.home));
    expect(find.byKey(const Key('hub.statusPill')), findsNothing);
    await pill(const HubStatus(HubReach.vpn));
    expect(find.byKey(const Key('hub.statusPill')), findsNothing);
    await pill(null);
    expect(find.byKey(const Key('hub.statusPill')), findsNothing);

    await pill(const HubStatus(HubReach.away));
    expect(find.text('Away'), findsOneWidget);
    await pill(const HubStatus(HubReach.unreachable));
    expect(find.text("Can't reach"), findsOneWidget);
    await pill(const HubStatus(HubReach.connecting));
    expect(find.text('Connecting'), findsOneWidget);
    await tester.tap(find.byKey(const Key('hub.statusPill')));
    expect(taps, 1);
  });

  testWidgets('the sheet: the phone offline, the hub off, signed out', (
    tester,
  ) async {
    Future<void> body(HubStatus s, HubWhy? why) async {
      await tester.pumpWidget(
        app(
          Scaffold(
            body: HubStatusBody(
              status: s,
              why: why,
              now: testNow,
              onRetry: () {},
            ),
          ),
        ),
      );
      await frames(tester);
    }

    await body(const HubStatus(HubReach.unreachable), HubWhy.phoneOffline);
    expect(find.text('This phone is offline'), findsOneWidget);
    expect(find.text('Check Wi-Fi or mobile data'), findsOneWidget);
    expect(find.byKey(const Key('hub.statusSeen')), findsNothing);
    await body(const HubStatus(HubReach.unreachable), HubWhy.hubOff);
    expect(find.text('Your hub may be off or offline'), findsOneWidget);
    expect(find.byKey(const Key('hub.statusRetry')), findsOneWidget);
    await body(const HubStatus(HubReach.signedOut), null);
    expect(find.text('Your hub removed this phone'), findsOneWidget);
    expect(find.text('Pair this phone again'), findsOneWidget);
    expect(find.byKey(const Key('hub.statusRetry')), findsNothing);
    await body(const HubStatus(HubReach.away), null);
    expect(find.text('Through the internet, not your Wi-Fi'), findsOneWidget);
  });

  testWidgets('the demo opens no sheet', (tester) async {
    late BuildContext ctx;
    await tester.pumpWidget(
      app(
        Builder(
          builder: (c) {
            ctx = c;
            return const SizedBox();
          },
        ),
      ),
    );
    unawaited(showHubStatusSheet(ctx, fakeHub()));
    await frames(tester);
    expect(find.byKey(const Key('hub.statusSheet')), findsNothing);
  });
}

Future<void> frames(WidgetTester t, [int n = 6]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}
