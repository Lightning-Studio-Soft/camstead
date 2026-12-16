import 'dart:math' as math;
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/history/presentation/widgets/clip_controls.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/features/sharing/presentation/widgets/role_labels.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// On a device: demo mode as each role (contracts/hub-api.md, "People:
/// roles, scopes and guests"). What every screen shows or hides for the
/// role, and what the demo hub refuses.
/// `tool/lock.sh emulator tool/capture_shots.sh <device> <out> integration_test/roles_test.dart`
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  final l = AppLocalizationsEn();
  void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
  void step(String s) => debugPrint('CAMSTEAD_STEP $s');

  const living = DemoHub.livingId;
  const door = DemoHub.doorId;
  const yard = DemoHub.yardId;
  const garage = DemoHub.garageId;
  const me = '0192a8f0-0000-7000-8000-00000000dd01';
  const others = [
    '0192a8f0-0000-7000-8000-00000000dd02',
    '0192a8f0-0000-7000-8000-00000000dd03',
    '0192a8f0-0000-7000-8000-00000000dd04',
  ];

  // Who sees what. Members and viewers get part of the home, so scope is
  // checked too (out of scope is invisible).
  final cases = <(HubRole, Scope, Set<String>)>[
    (HubRole.owner, Scope.everything, {living, door, yard, garage}),
    (HubRole.admin, Scope.everything, {living, door, yard, garage}),
    (
      HubRole.member,
      const Scope(
        all: false,
        groups: [DemoHub.indoorsGroupId],
        cameras: [yard],
      ),
      {living, yard},
    ),
    (
      HubRole.viewer,
      const Scope(
        all: false,
        groups: [DemoHub.indoorsGroupId, DemoHub.outsideGroupId],
      ),
      {living, door, yard},
    ),
    (HubRole.guest, const Scope(all: false, cameras: [living]), {living}),
  ];

  for (final (role, scope, visible) in cases) {
    testWidgets('demo as $role', (tester) async {
      final checked = <String>[];
      final controls = role.controls;
      final manages = role.manages;
      final owner = role == HubRole.owner;

      await launchApp(tester, demoRole: role, demoScope: scope);
      await enterDemo(tester);
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      final hub = sessions.active!;
      expect(hub, isA<FakeHubRepository>());
      expect(hub.role, role, reason: 'demo runs as the asked role');

      step('${role.name} 1');
      // 1. Cameras: only the cameras in scope; Add for managers, Home/Away
      // for controllers.
      final grid = await _gridUntil(tester, visible);
      expect(grid, visible);
      _present(find.byKey(const Key('cameras.add')), manages);
      _present(find.byKey(const Key('cameras.mode')), controls);
      if (controls) {
        await tapOn(tester, find.byKey(const Key('mode.away')));
        await pumpFor(tester, const Duration(seconds: 2));
        await tapOn(tester, find.byKey(const Key('mode.home')));
        await pumpFor(tester, const Duration(seconds: 2));
      }
      checked.add(
        'grid ${grid.length} cameras'
        '${manages ? ', add' : ''}'
        '${controls ? ', Home/Away switched' : ', no Home/Away'}',
      );
      if (role == HubRole.owner || role == HubRole.member) {
        await shot(
          tester,
          role == HubRole.owner ? '01_owner_cameras' : '04_member_cameras',
        );
      } else if (role == HubRole.viewer) {
        await shot(tester, '07_viewer_cameras');
      }

      step('${role.name} 2');
      // 2. Live view of the Living Room (PTZ, siren, talk, privacy, SD).
      await tapOn(tester, find.byKey(const Key('camera.$living')));
      await waitFor(tester, find.text(l.liveStatusSd));
      final snapshot = find.byKey(const Key('live.snapshot'));
      await waitFor(tester, snapshot);
      await tester.ensureVisible(snapshot);
      await pumpFor(tester, const Duration(milliseconds: 500));
      // Built in the same column as the snapshot button, so absent means
      // hidden, not just not built yet.
      for (final k in [
        // The joystick is behind it on a phone (2026-12-04).
        'live.tile.controls',
        'live.siren',
        'live.record',
        'live.privacy',
      ]) {
        _present(find.byKey(Key(k)), controls, reason: k);
      }
      expect(find.byKey(const Key('live.recordings')), findsOneWidget);
      // Talk and sound sit on the video, which a shorter phone scrolled
      // past to reach the snapshot button.
      await scrollToTop(tester);
      _present(find.byKey(const Key('live.talk')), controls, reason: 'talk');
      expect(find.byKey(const Key('live.sound')), findsOneWidget);
      checked.add(
        controls
            ? 'live: joystick, siren, talk, record, privacy'
            : 'live: watch, sound, snapshot and SD card only',
      );
      final liveShot = switch (role) {
        HubRole.owner => '02_owner_live',
        HubRole.member => '05_member_live',
        HubRole.viewer => '08_viewer_live',
        HubRole.guest => '11_guest_live',
        HubRole.admin => null,
      };
      if (liveShot != null) await shot(tester, liveShot);
      await scrollToTop(tester);
      await tapOn(tester, find.byKey(const Key('live.back')));
      await pumpFor(tester, const Duration(seconds: 1));

      // The Backyard light (members and up), when it's in scope.
      if (visible.contains(yard)) {
        await tapOn(tester, find.byKey(const Key('camera.$yard')));
        await waitFor(tester, find.text(l.liveStatusSd));
        await waitFor(tester, snapshot);
        await tester.ensureVisible(snapshot);
        await pumpFor(tester, const Duration(milliseconds: 500));
        _present(
          find.byKey(const Key('live.light')),
          controls,
          reason: 'light',
        );
        _present(
          find.byKey(const Key('live.siren')),
          controls,
          reason: 'yard siren',
        );
        expect(find.byKey(const Key('live.joystick')), findsNothing);
        checked.add(
          controls ? 'yard light + siren' : 'yard: no light, no siren',
        );
        await scrollToTop(tester);
        await tapOn(tester, find.byKey(const Key('live.back')));
        await pumpFor(tester, const Duration(seconds: 1));
      }

      step('${role.name} 3');
      // 3. History: a finished clip. Keep, rename and trim for controllers,
      // delete for managers, share for everyone.
      router.go(AppRoutes.history);
      await waitFor(tester, find.byKey(const Key('history.list')));
      final clips = (await hub.clips()).valueOrNull!.clips;
      expect(clips.every((c) => visible.contains(c.cameraId)), isTrue);
      final ready = {
        for (final c in clips)
          if (!c.recording) 'clip.${c.id}',
      };
      final card = find.byWidgetPredicate(
        (w) =>
            w.key is ValueKey<String> &&
            ready.contains((w.key! as ValueKey<String>).value),
      );
      await tapOn(tester, card);
      final share = find.byKey(const Key('clip.share'));
      await waitFor(tester, share);
      for (final k in ['clip.save', 'clip.rename', 'clip.trim']) {
        _present(find.byKey(Key(k)), controls, reason: k);
      }
      _present(find.byKey(const Key('clip.delete')), manages, reason: 'delete');
      // Everyone can share once the video is here.
      await waitUntil(
        tester,
        'share ready',
        () => tester.widget<ClipActionButton>(share).onTap != null,
      );
      checked.add(
        'clip: share'
        '${controls ? ', keep, rename, trim' : ''}'
        '${manages ? ', delete' : ''}',
      );
      if (role == HubRole.viewer) await shot(tester, '09_viewer_clip');
      await tester.pageBack();
      await pumpFor(tester, const Duration(seconds: 1));

      step('${role.name} 4');
      // 4. Settings: Home & Away for controllers, Clip storage for managers.
      router.go(AppRoutes.settings);
      await waitFor(tester, find.byKey(const Key('settings.cameras')));
      _present(find.byKey(const Key('settings.homeAway')), controls);
      _present(find.byKey(const Key('settings.storage')), manages);
      expect(find.byKey(const Key('settings.hub')), findsOneWidget);
      checked.add(
        'settings: ${[if (controls) 'Home & Away', if (manages) 'Clip storage', 'Hub', 'Cameras'].join(', ')}',
      );

      // Home & Away: members read it; only managers change the rules.
      if (controls) {
        await tapOn(tester, find.byKey(const Key('settings.homeAway')));
        await waitFor(tester, find.byKey(const Key('homeAway.rule.0')));
        await pumpFor(tester, const Duration(milliseconds: 600));
        _present(find.byKey(const Key('homeAway.addRule')), manages);
        final rule = tester.widget<CsRow>(
          find.byKey(const Key('homeAway.rule.0')),
        );
        expect(rule.onTap != null, manages, reason: 'rules editable');
        final shareRow = tester.widget<CsSwitchRow>(
          find.byKey(const Key('homeAway.share')),
        );
        expect(shareRow.onChanged, isNotNull, reason: 'presence sharing');
        if (!manages) {
          await reveal(tester, find.text(l.settingsHomeAwayOwnerOnly));
          await shot(tester, '06_member_home_away');
        }
        checked.add(
          manages ? 'Home & Away rules editable' : 'Home & Away read only',
        );
        router.go(AppRoutes.settings);
        await waitFor(tester, find.byKey(const Key('settings.cameras')));
      }

      step('${role.name} 5');
      // 5. Settings → Cameras: rename, remove and camera settings for
      // managers only.
      await tapOn(tester, find.byKey(const Key('settings.cameras')));
      final manageRow = find.byKey(const Key('manage.$living'));
      await waitFor(tester, manageRow);
      for (final id in [living, door, yard, garage]) {
        _present(
          find.byKey(Key('manage.$id')),
          visible.contains(id),
          reason: 'settings camera $id',
        );
      }
      _present(find.byKey(const Key('manage.add')), manages);
      _present(find.byKey(const Key('manage.groups')), manages);
      expect(tester.widget<CsRow>(manageRow).onTap != null, manages);
      if (manages) {
        await tapOn(tester, manageRow);
        final name = find.byKey(const Key('cameraSettings.name'));
        await waitFor(tester, name);
        expect(tester.widget<CsRow>(name).onTap, isNotNull);
        await reveal(tester, find.byKey(const Key('cameraSettings.remove')));
        await scrollToTop(tester);
        final display = find.byKey(const Key('cameraSettings.display'));
        await reveal(tester, display);
        await tapOn(tester, display);
        await waitFor(tester, find.byKey(const Key('controls.hdFps')));
        checked.add('camera settings open');
      } else {
        // Even a deep link finds the door shut.
        router.go(SettingsPaths.cameraControls(living));
        await waitFor(tester, find.text(l.settingsControlsOwner));
        // The link left the tab shell: let its page finish leaving before
        // going back in, or go_router builds the shell twice (duplicate
        // GlobalKey).
        await pumpFor(tester, const Duration(seconds: 1));
        expect(find.byKey(const Key('controls.section.sounds')), findsNothing);
        checked.add('camera settings locked');
        if (role == HubRole.guest) {
          await shot(tester, '12_guest_camera_settings');
        }
      }

      step('${role.name} 6');
      // 6. Settings → Hub: people and invites for managers; the hub's name
      // for the owner.
      router.go(AppRoutes.settings);
      await waitFor(tester, find.byKey(const Key('settings.hub')));
      await tapOn(tester, find.byKey(const Key('settings.hub')));
      await waitFor(tester, find.byKey(const Key('device.$me')));
      await pumpFor(tester, const Duration(milliseconds: 600));
      expect(find.text(roleLabel(l, role)), findsWidgets);
      bool renames() =>
          tester.widget<CsRow>(find.byKey(const Key('hub.name'))).onTap != null;
      if (owner) {
        await waitUntil(tester, 'the hub loaded', renames);
      } else {
        expect(renames(), isFalse, reason: 'only the owner renames the hub');
      }
      _present(find.byKey(const Key('hub.activity')), manages);
      await reveal(tester, find.byKey(const Key('hub.forget')));
      for (final id in others) {
        _present(find.byKey(Key('device.$id')), manages, reason: 'device $id');
        _present(
          find.byKey(Key('device.remove.$id')),
          manages,
          reason: 'remove $id',
        );
      }
      _present(find.byKey(const Key('hub.invite')), manages);
      checked.add(
        manages
            ? 'people: 4 phones, 3 removable, invite'
            : 'people: only this phone, no invite',
      );
      if (!manages) {
        // This phone's row names the cameras it sees (it said "No cameras"
        // while groups loaded for owners and admins only).
        await pumpFor(tester, const Duration(seconds: 1));
        expect(find.textContaining('No cameras'), findsNothing);
        checked.add('own row names its cameras');
      }
      if (role == HubRole.viewer) await shot(tester, '10_viewer_hub');
      if (manages) {
        await tapOn(tester, find.byKey(const Key('hub.invite')));
        // The form's top (Create is built only once scrolled to).
        await waitFor(tester, find.byKey(const Key('access.role.member')));
        _present(find.byKey(const Key('access.role.admin')), owner);
        for (final r in [HubRole.member, HubRole.viewer, HubRole.guest]) {
          expect(find.byKey(Key('access.role.${r.name}')), findsOneWidget);
        }
        expect(find.byKey(const Key('access.role.owner')), findsNothing);
        checked.add(
          'invite roles: ${[for (final r in role.grantable) r.name].join('/')}',
        );
        if (role == HubRole.admin) await shot(tester, '03_admin_invite');
      }

      step('${role.name} 7');
      // 7. The demo hub answers like a real one (the contract's table).
      final answers = await _answers(hub);
      final expected = {
        'ptz': controls,
        'setMode': controls,
        'cameraSettings': manages,
        'storage': manages,
        'invite': manages,
        'renameHub': owner,
        'awayAccess': owner,
      };
      expect(answers, {
        for (final e in expected.entries) e.key: e.value ? 'ok' : 'forbidden',
      });
      final refused = [
        for (final e in expected.entries)
          if (!e.value) e.key,
      ];
      checked.add(
        'hub refuses: ${refused.isEmpty ? 'nothing' : refused.join(', ')}',
      );

      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));
      result('${role.name}: ${checked.join('; ')}');
    });
  }

  testWidgets('demo as a guest outside their hours', (tester) async {
    late _GuestHub hub;
    await launchApp(tester, openDemo: () => hub = _GuestHub());
    await enterDemo(tester);
    final router = GetIt.I<GoRouter>();
    expect(GetIt.I<HubSessions>().active, same(hub));
    final checked = <String>[];

    // No hours left before the end date: paused.
    await waitFor(tester, find.byKey(const Key('cameras.outsideHours')));
    await waitFor(tester, find.text(l.sharingPaused));
    expect(find.text(l.sharingPausedHelper), findsOneWidget);
    expect(find.byKey(const Key('camera.$living')), findsNothing);
    expect(find.byKey(const Key('cameras.mode')), findsNothing);
    checked.add('paused, no cameras');
    await shot(tester, '13_guest_paused');

    // Hours start again later: "Back at …".
    hub.from = const Clock().now().add(const Duration(hours: 2));
    await tester.tap(find.byKey(const Key('cameras.retry')));
    await waitFor(tester, find.textContaining(l.sharingBackAt('').trim()));
    expect(find.text(l.sharingBackAtHelper), findsOneWidget);
    checked.add('back at a time');
    await shot(tester, '14_guest_back_at');

    // History says why it's empty.
    router.go(AppRoutes.history);
    await waitFor(tester, find.text(l.errorOutsideHours));
    checked.add('history outside hours');
    await shot(tester, '15_guest_history');

    // Settings → Hub marks this phone.
    router.go(AppRoutes.settings);
    await tapOn(tester, find.byKey(const Key('settings.hub')));
    await waitFor(tester, find.textContaining(l.sharingOutsideHours));
    checked.add('hub: this phone outside hours');
    await shot(tester, '16_guest_hub');

    // The hours start: Retry shows the camera.
    hub.outside = false;
    router.go(AppRoutes.cameras);
    await waitFor(tester, find.byKey(const Key('cameras.retry')));
    await pumpFor(tester, const Duration(milliseconds: 500));
    await tester.tap(find.byKey(const Key('cameras.retry')));
    await waitFor(tester, find.byKey(const Key('camera.$living')));
    expect(find.byKey(const Key('cameras.outsideHours')), findsNothing);
    checked.add('hours start: camera back after Retry');
    result('guest outside hours: ${checked.join('; ')}');
  });
}

/// [finder] finds one widget when [shown], else none.
void _present(Finder finder, bool shown, {String? reason}) =>
    expect(finder, shown ? findsWidgets : findsNothing, reason: reason);

/// The camera ids on the grid, scrolled top to bottom, once they equal
/// [expected] (the grid shows cached cameras first, then the hub's).
Future<Set<String>> _gridUntil(
  WidgetTester tester,
  Set<String> expected,
) async {
  final list = find.byKey(const Key('cameras.list'));
  await waitFor(tester, list);
  final tiles = find.byWidgetPredicate(
    (w) =>
        w.key is ValueKey<String> &&
        (w.key! as ValueKey<String>).value.startsWith('camera.0'),
  );
  var seen = <String>{};
  final end = DateTime.now().add(const Duration(seconds: 20));
  while (DateTime.now().isBefore(end)) {
    await pumpFor(tester, const Duration(milliseconds: 500));
    final position = tester
        .state<ScrollableState>(
          find.descendant(of: list, matching: find.byType(Scrollable)).first,
        )
        .position;
    seen = <String>{};
    void collect() {
      for (final e in tiles.evaluate()) {
        seen.add((e.widget.key! as ValueKey<String>).value.substring(7));
      }
    }

    position.jumpTo(0);
    await pumpFor(tester, const Duration(milliseconds: 200));
    collect();
    while (position.extentAfter > 0) {
      position.jumpTo(
        math.min(position.pixels + 300, position.maxScrollExtent),
      );
      await pumpFor(tester, const Duration(milliseconds: 200));
      collect();
    }
    position.jumpTo(0);
    await pumpFor(tester, const Duration(milliseconds: 300));
    if (seen.length == expected.length && seen.containsAll(expected)) break;
  }
  return seen;
}

/// What the demo hub answers this role: "ok", "forbidden" or another
/// failure. Only calls that change nothing (or set what is already set).
Future<Map<String, String>> _answers(HubRepository hub) async {
  Future<String> answer<T>(Future<Result<T>> call) async {
    final r = await call;
    return r.isOk ? 'ok' : r.failureOrNull!.kind.name;
  }

  return {
    'ptz': await answer(hub.ptz(DemoHub.livingId, const PtzRequest.stop())),
    'setMode': await answer(hub.setMode(HubMode.home)),
    'cameraSettings': await answer(
      hub.cameraSettings(DemoHub.livingId, 'sounds'),
    ),
    'storage': await answer(hub.storageTarget()),
    'invite': await answer(
      hub.createInvite(const InviteRequest(role: HubRole.member)),
    ),
    'renameHub': await answer(hub.renameHub('Home')),
    'awayAccess': await answer(hub.cloudSettings()),
  };
}

/// The demo hub for a guest whose set hours are over (contracts/hub-api.md,
/// "Outside the hours"): camera, event, clip and group routes answer
/// `403 outside_hours` until [outside] is false. [from] is when the hours
/// start again (none: paused until the end date).
class _GuestHub extends FakeHubRepository {
  _GuestHub()
    : super(
        clock: const Clock(),
        role: HubRole.guest,
        scope: const Scope(all: false, cameras: [DemoHub.livingId]),
        latency: demoLatency,
      );

  bool outside = true;
  DateTime? from;

  static const _closed = AppFailure(
    FailureKind.outsideHours,
    code: 'outside_hours',
    status: 403,
  );

  @override
  Future<Result<List<Camera>>> cameras() async =>
      outside ? const Err(_closed) : await super.cameras();

  @override
  Future<Result<Camera>> camera(String id) async =>
      outside ? const Err(_closed) : await super.camera(id);

  @override
  Future<Result<List<Group>>> groups() async =>
      outside ? const Err(_closed) : await super.groups();

  @override
  Future<Result<EventPage>> events({
    String? cameraId,
    String? kind,
    String? before,
    int limit = 50,
  }) async => outside
      ? const Err(_closed)
      : await super.events(
          cameraId: cameraId,
          kind: kind,
          before: before,
          limit: limit,
        );

  @override
  Future<Result<ClipPage>> clips({
    String? cameraId,
    String? kind,
    bool? kept,
    String? before,
    int limit = 50,
  }) async => outside
      ? const Err(_closed)
      : await super.clips(
          cameraId: cameraId,
          kind: kind,
          kept: kept,
          before: before,
          limit: limit,
        );

  @override
  Future<Result<Uint8List>> snapshot(
    String cameraId, {
    String stream = 'sub',
  }) async => outside
      ? const Err(_closed)
      : await super.snapshot(cameraId, stream: stream);

  @override
  Future<Result<Device>> currentDevice() async =>
      (await super.currentDevice()).map(_mark);

  @override
  Future<Result<List<Device>>> devices() async =>
      (await super.devices()).map((all) => [for (final d in all) _mark(d)]);

  Device _mark(Device d) => !outside || !d.current
      ? d
      : Device(
          id: d.id,
          name: d.name,
          platform: d.platform,
          role: d.role,
          pairedAt: d.pairedAt,
          lastSeenAt: d.lastSeenAt,
          current: true,
          scope: d.scope,
          access: AccessState.outsideHours,
          accessFrom: from,
        );
}
