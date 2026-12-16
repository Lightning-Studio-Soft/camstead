import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/onboarding/domain/setup_guide.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';

/// A real home (the demo hides the guide).
class RealHome extends FakeHubRepository {
  RealHome({super.role}) : super(clock: testClock, bundle: DiskBundle());
  @override
  bool get isDemo => false;
}

HubInfo hubInfo({String? helper}) => HubInfo(
  id: 'h1',
  name: 'Home',
  version: '1',
  time: testNow,
  cameraCount: 1,
  mode: HubMode.home,
  publicKey: 'k',
  lanAddresses: const [],
  vpnAddresses: const [],
  helperUrl: helper,
);

void main() {
  late LocalPrefs prefs;
  late FakeAlertPermission permission;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    permission = FakeAlertPermission();
  });

  SetupGuideCubit guide({
    GuideSetup setup = GuideSetup.owner,
    FakeHubRepository? hub,
    Clock? clock,
    DateTime? pairedAt,
    bool kept = false,
  }) {
    final c = SetupGuideCubit(
      hub: hub ?? RealHome(),
      prefs: prefs,
      permission: permission,
      setup: setup,
      clock: clock ?? testClock,
      pairedAt: pairedAt ?? testNow,
      hubKept: () => kept,
    );
    addTearDown(c.close);
    return c;
  }

  test('an owner has three steps, ticked from the real state', () async {
    final c = guide();
    await c.start();
    expect(c.state.steps, [GuideStep.camera, GuideStep.alerts, GuideStep.away]);
    // No camera yet: the cameras' own empty screen, not the card.
    expect(c.state.visible, isFalse);
    c.sync(cameras: 1, mode: HubMode.home, hub: hubInfo());
    expect(
      (c.state.visible, c.state.doneCount, c.state.next),
      (true, 1, GuideStep.alerts),
    );
    // Away alone isn't enough: the phone must allow alerts too.
    c.sync(cameras: 1, mode: HubMode.away, hub: hubInfo());
    expect(c.state.facts.done(GuideStep.alerts), isFalse);
    permission.access = AlertAccess.on;
    await c.refreshAccess();
    expect(c.state.doneCount, 2);
    c.sync(
      cameras: 1,
      mode: HubMode.away,
      hub: hubInfo(helper: 'https://h'),
    );
    expect((c.state.allDone, c.state.visible), (true, false));
    // Finished once: it stays finished, even back at Home.
    expect(prefs.getBool(SetupGuideCubit.doneKey('demo-hub')), isNull);
    expect(prefs.getBool(SetupGuideCubit.doneKey(c.hub.hubId)), isTrue);
    final again = guide();
    await again.start();
    again.sync(cameras: 1, mode: HubMode.home, hub: hubInfo());
    expect(again.state.visible, isFalse);
  });

  test('members get two steps; a viewer needs only the permission', () async {
    final c = guide(
      setup: GuideSetup.member,
      hub: RealHome(role: HubRole.viewer),
    );
    await c.start();
    expect(c.state.steps, [GuideStep.alerts, GuideStep.away]);
    c.sync(cameras: 0, hub: hubInfo());
    expect(c.state.visible, isTrue, reason: 'no camera step to wait for');
    permission.access = AlertAccess.on;
    await c.refreshAccess();
    expect(c.state.facts.done(GuideStep.alerts), isTrue);
  });

  test('phone only: step 3 is keeping a hub on', () async {
    final c = guide(setup: GuideSetup.phoneOnly, kept: true);
    await c.start();
    expect(c.state.steps.last, GuideStep.hubOn);
    c.sync(cameras: 2, hub: hubInfo());
    expect(c.state.facts.done(GuideStep.hubOn), isTrue);
  });

  test('a computer: step 2 is a phone paired with the hub', () async {
    final c = guide(setup: GuideSetup.desktop);
    await c.start();
    expect(c.state.steps[1], GuideStep.phoneAlerts);
    // The demo household has phones besides this device.
    expect(c.state.facts.phones, greaterThan(0));
    expect(c.state.facts.done(GuideStep.phoneAlerts), isTrue);
  });

  test('Hide for now comes back after 3 days', () async {
    final c = guide();
    await c.start();
    c.sync(cameras: 1, hub: hubInfo());
    await c.hideForNow();
    expect(c.state.visible, isFalse);
    final soon = guide(
      clock: Clock.fixed(testNow.add(const Duration(days: 2))),
    );
    await soon.start();
    soon.sync(cameras: 1, hub: hubInfo());
    expect(soon.state.visible, isFalse);
    final later = guide(
      clock: Clock.fixed(testNow.add(const Duration(days: 4))),
    );
    await later.start();
    later.sync(cameras: 1, hub: hubInfo());
    expect(later.state.visible, isTrue);
  });

  test("Don't show again, until Settings reopens it", () async {
    final c = guide();
    await c.start();
    c.sync(cameras: 1, hub: hubInfo());
    await c.dontShowAgain();
    final next = guide();
    await next.start();
    next.sync(cameras: 1, hub: hubInfo());
    expect(next.state.visible, isFalse);
    // Settings → Setup guide: the guide on screen reads its prefs again.
    await SetupGuideCubit.reopen(prefs, next.hub.hubId);
    await Future<void>.delayed(Duration.zero);
    expect(next.state.visible, isTrue);
  });

  // The owner's "Setup guide just takes me to home page" (2026-12-14).
  group('Settings opens it', () {
    test('with every step done: shown, until closed', () async {
      permission.access = AlertAccess.on;
      final c = guide();
      await c.start();
      void home() => c.sync(
        cameras: 1,
        mode: HubMode.away,
        hub: hubInfo(helper: 'https://h'),
      );
      home();
      expect((c.state.allDone, c.state.visible), (true, false));
      await SetupGuideCubit.reopen(prefs, c.hub.hubId);
      await pumpEventQueue();
      expect((c.state.allDone, c.state.visible), (true, true));
      // The cameras' list answers again: still there.
      home();
      expect(c.state.visible, isTrue);
      // And after the app opens again.
      final again = guide();
      await again.start();
      again.sync(
        cameras: 1,
        mode: HubMode.away,
        hub: hubInfo(helper: 'https://h'),
      );
      expect(again.state.visible, isTrue);
      await again.finish();
      expect(again.state.visible, isFalse);
      final closed = guide();
      await closed.start();
      expect(closed.state.visible, isFalse);
    });

    test('with no camera yet: shown too', () async {
      final c = guide();
      await c.start();
      c.sync(cameras: 0, mode: HubMode.home, hub: hubInfo());
      expect(c.state.visible, isFalse);
      await SetupGuideCubit.reopen(prefs, c.hub.hubId);
      await pumpEventQueue();
      expect(c.state.visible, isTrue);
      await c.hideForNow();
      expect(c.state.visible, isFalse);
    });
  });

  test('a home paired over 30 days ago shows no guide', () async {
    final c = guide(pairedAt: testNow.subtract(const Duration(days: 40)));
    await c.start();
    c.sync(cameras: 1, hub: hubInfo());
    expect(c.state.visible, isFalse);
  });

  test('the demo shows no guide and asks nothing', () async {
    final c = guide(hub: fakeHub());
    await c.start();
    expect(c.state.visible, isFalse);
    expect(c.state.facts.access, AlertAccess.notNeeded);
    expect(permission.asked, 0);
  });
}
