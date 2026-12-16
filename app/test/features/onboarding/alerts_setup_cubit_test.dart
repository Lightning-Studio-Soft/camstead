import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/onboarding/presentation/cubit/alerts_setup_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import 'setup_guide_cubit_test.dart' show RealHome, hubInfo;

/// A hub that has no push address for this phone the first [none] times.
class _Push extends RealHome {
  _Push({this.none = 0, this.helper});
  int none;
  int asked = 0;

  /// The hub's cloud (`helperUrl`); null when it has none.
  String? helper;

  /// The hub doesn't answer `GET /v1/hub`.
  bool down = false;

  @override
  Future<Result<int>> sendTestAlert() async {
    asked++;
    return Ok(asked <= none ? 0 : 1);
  }

  @override
  Future<Result<HubInfo>> hub() async => down
      ? const Err(AppFailure(FailureKind.offline))
      : Ok(hubInfo(helper: helper));
}

/// The bloc's stream hands each state over a microtask later.
Future<void> pumpEvents() => Future<void>.delayed(Duration.zero);

void main() {
  AlertsSetupCubit sheet(RealHome hub, FakeAlertPermission p) {
    final c = AlertsSetupCubit(
      hub: hub,
      permission: p,
      retryAfter: Duration.zero,
    );
    addTearDown(c.close);
    return c;
  }

  test(
    'explains first; Turn on asks, switches to Away, sends a test',
    () async {
      final hub = _Push();
      await hub.setMode(HubMode.home);
      // Nothing alerts at Home.
      final settings = (await hub.notificationSettings()).valueOrNull!;
      await hub.setNotificationSettings(
        settings.copyWith(
          cameras: {
            for (final e in settings.cameras!.entries)
              e.key: CameraAlerts(
                home: {for (final k in e.value.home.keys) k: false},
                away: e.value.away,
              ),
          },
        ),
      );
      final p = FakeAlertPermission();
      final c = sheet(hub, p);
      final effects = <AlertsEffect?>[];
      c.stream.listen((s) => effects.add(s.effect));
      await c.load();
      expect((c.state.stage, p.asked), (AlertsStage.explain, 0));
      expect(c.state.turnsAway, isTrue);
      await c.turnOn();
      expect(p.asked, 1);
      expect((await hub.mode()).valueOrNull?.mode, HubMode.away);
      expect(c.state.stage, AlertsStage.on);
      await pumpEvents();
      expect(hub.asked, 1);
      expect(effects, contains(AlertsEffect.testSent));
    },
  );

  test('a doorbell alerts at Home: Turn on leaves the home at Home', () async {
    final hub = _Push();
    await hub.setMode(HubMode.home);
    final c = sheet(hub, FakeAlertPermission());
    await c.load();
    expect(c.state.stage, AlertsStage.explain);
    expect(c.state.turnsAway, isFalse);
    await c.turnOn();
    expect((await hub.mode()).valueOrNull?.mode, HubMode.home);
    expect(c.state.stage, AlertsStage.on);
    expect(hub.asked, 1);
  });

  test('refused: only the settings can turn alerts on', () async {
    final p = FakeAlertPermission(grant: false);
    final hub = _Push();
    final c = sheet(hub, p);
    await c.load(mode: HubMode.home);
    await c.turnOn();
    expect(c.state.stage, AlertsStage.blocked);
    expect((await hub.mode()).valueOrNull?.mode, isNot(HubMode.away));
    await c.openSettings();
    expect(p.settingsOpened, 1);
    // Turned on there: back in the app, it carries on.
    p.access = AlertAccess.on;
    await c.recheck();
    expect(c.state.stage, AlertsStage.on);
  });

  test('allowed and in Away already: straight to Send test', () async {
    final c = sheet(_Push(), FakeAlertPermission(access: AlertAccess.on));
    await c.load(mode: HubMode.away);
    expect(c.state.stage, AlertsStage.on);
  });

  test('no push address yet: tried again once, then says so', () async {
    final hub = _Push(none: 2);
    final c = sheet(hub, FakeAlertPermission(access: AlertAccess.on));
    final effects = <AlertsEffect?>[];
    c.stream.listen((s) => effects.add(s.effect));
    await c.load(mode: HubMode.away);
    await c.sendTest();
    await pumpEvents();
    expect(hub.asked, 2);
    expect(effects, contains(AlertsEffect.testNotSent));
    expect(c.state.sending, isFalse);
    // Registered meanwhile: the retry goes.
    final late = _Push(none: 1);
    final c2 = sheet(late, FakeAlertPermission(access: AlertAccess.on));
    final e2 = <AlertsEffect?>[];
    c2.stream.listen((s) => e2.add(s.effect));
    await c2.sendTest();
    await pumpEvents();
    expect((late.asked, e2.contains(AlertsEffect.testSent)), (2, true));
  });

  group('a hub with no cloud', () {
    AlertsSetupCubit checking(_Push hub, FakeAlertPermission p) {
      final c = AlertsSetupCubit(
        hub: hub,
        permission: p,
        retryAfter: Duration.zero,
        checksCloud: true,
      );
      addTearDown(c.close);
      return c;
    }

    test('One more step instead of a test that cannot arrive', () async {
      final hub = _Push(helper: null);
      await hub.setMode(HubMode.home);
      final c = checking(hub, FakeAlertPermission());
      await c.load();
      expect((c.state.stage, c.state.noCloud), (AlertsStage.explain, true));
      await c.turnOn();
      await pumpEvents();
      expect((c.state.stage, c.state.noCloud), (AlertsStage.on, true));
      expect(hub.asked, 0, reason: 'no test without a cloud');
    });

    test('with a cloud: Send test as before', () async {
      final hub = _Push(helper: 'https://api.mycamstead.com');
      final c = checking(hub, FakeAlertPermission(access: AlertAccess.on));
      final effects = <AlertsEffect?>[];
      c.stream.listen((s) => effects.add(s.effect));
      await c.load(mode: HubMode.away);
      expect((c.state.stage, c.state.noCloud), (AlertsStage.on, false));
      await c.sendTest();
      await pumpEvents();
      expect(effects, contains(AlertsEffect.testSent));
    });

    test('cloud turned off since: the test says why, not a toast', () async {
      final hub = _Push(none: 2, helper: 'https://api.mycamstead.com');
      final c = checking(hub, FakeAlertPermission(access: AlertAccess.on));
      final effects = <AlertsEffect?>[];
      c.stream.listen((s) => effects.add(s.effect));
      await c.load(mode: HubMode.away);
      hub.helper = null;
      await c.sendTest();
      await pumpEvents();
      expect((c.state.noCloud, c.state.sending), (true, false));
      expect(effects, isNot(contains(AlertsEffect.testNotSent)));
    });

    test('a hub that does not answer: no claim either way', () async {
      final hub = _Push(helper: null)..down = true;
      final c = checking(hub, FakeAlertPermission(access: AlertAccess.on));
      await c.load(mode: HubMode.away);
      expect(c.state.noCloud, isFalse);
    });
  });

  test('the demo hub counts test alerts', () async {
    final hub = fakeHub();
    expect((await hub.sendTestAlert()).valueOrNull, 1);
    expect(hub.testAlerts, 1);
  });
}
