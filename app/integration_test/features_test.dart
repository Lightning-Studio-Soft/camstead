import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/history/presentation/widgets/clip_controls.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// On a device: features that had no journey, in demo mode as the owner.
/// Shares stop where the system share sheet would open (RecordingSharer).
/// `tool/lock.sh emulator tool/capture_shots.sh <device> <out> integration_test/features_test.dart`
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  final l = AppLocalizationsEn();
  void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
  const living = DemoHub.livingId;
  const yard = DemoHub.yardId;

  /// The app in demo mode as the owner; the demo hub and the shares it
  /// would have sent to the share sheet.
  Future<(FakeHubRepository, RecordingSharer)> start(
    WidgetTester tester,
  ) async {
    final sharer = RecordingSharer();
    await launchApp(tester, demoRole: HubRole.owner, sharer: sharer);
    await enterDemo(tester);
    final hub = GetIt.I<HubSessions>().active! as FakeHubRepository;
    return (hub, sharer);
  }

  /// Opens a camera's live view and waits for the picture.
  Future<void> openLive(WidgetTester tester, String cameraId) async {
    GetIt.I<GoRouter>().go(AppRoutes.cameras);
    await tapOn(tester, find.byKey(Key('camera.$cameraId')));
    await waitFor(tester, find.text(l.liveStatusSd));
    await pumpFor(tester, const Duration(milliseconds: 500));
  }

  testWidgets('siren, in demo mode only', (tester) async {
    final (hub, _) = await start(tester);
    await openLive(tester, living);
    final siren = find.byKey(const Key('live.siren'));
    await waitFor(tester, siren);
    await tester.ensureVisible(siren);
    await pumpFor(tester, const Duration(milliseconds: 500));

    // Never sound a real camera's siren during automated tests.
    final sessions = GetIt.I<HubSessions>();
    final active = sessions.active;
    if (!sessions.isDemo ||
        active is! FakeHubRepository ||
        !identical(active, hub) ||
        active.hubId != DemoHub.hubId) {
      fail('the siren journey only runs against the demo hub');
    }
    List<Object> sirens() => [
      for (final c in hub.commands)
        if (c.$2 is SirenRequest) c.$2,
    ];

    // A tap is not a hold.
    await tester.tap(siren);
    await pumpFor(tester, const Duration(seconds: 2));
    expect(sirens(), isEmpty, reason: 'a tap never sounds the siren');

    // A full hold sounds it, the toast stops it.
    final hold = await tester.startGesture(tester.getCenter(siren));
    await pumpFor(tester, const Duration(milliseconds: 2200));
    await hold.up();
    await waitFor(tester, find.byKey(const Key('live.sirenStop')));
    expect(find.text(l.liveSirenOn), findsOneWidget);
    expect(sirens(), [const SirenRequest.on()]);
    await shot(tester, '17_siren_on', before: Duration.zero);
    await tester.tap(find.byKey(const Key('live.sirenStop')).hitTestable());
    await waitFor(tester, find.text(l.liveSirenOff));
    expect(sirens(), [const SirenRequest.on(), const SirenRequest.off()]);
    expect(hub.commands.where((c) => c.$2 is SirenRequest).map((c) => c.$1), [
      living,
      living,
    ]);
    result(
      'siren: a tap does nothing; a hold sounds it, Stop turns it off (demo hub)',
    );
  });

  testWidgets('two-way talk', (tester) async {
    await start(tester);
    await openLive(tester, living);
    final talk = find.byKey(const Key('live.talk'));
    String label() => tester.widget<CsCircleButton>(talk).semanticsLabel;
    expect(label(), l.liveTalk);
    await tester.tap(talk);
    await waitUntil(tester, 'talking', () => label() == l.liveStopTalk);
    await shot(tester, '18_talk_on');
    await tester.tap(talk);
    await waitUntil(tester, 'stopped talking', () => label() == l.liveTalk);

    // Leaving the view ends the talk.
    await tester.tap(talk);
    await waitUntil(tester, 'talking again', () => label() == l.liveStopTalk);
    await scrollToTop(tester);
    await tapOn(tester, find.byKey(const Key('live.back')));
    await pumpFor(tester, const Duration(seconds: 1));
    await openLive(tester, living);
    expect(label(), l.liveTalk);
    result('talk: on, off, and off after leaving (demo: no microphone)');
  });

  testWidgets('snapshot and light', (tester) async {
    final (hub, sharer) = await start(tester);
    await openLive(tester, living);
    await tapOn(tester, find.byKey(const Key('live.snapshot')));
    // The still opens in a sheet: Download or Share (2026-10-17).
    final share = find.byKey(const Key('snapshot.share'));
    await waitFor(tester, share);
    await tapOn(tester, share);
    await waitUntil(tester, 'a shared picture', () => sharer.shared.isNotEmpty);
    final name = sharer.shared.single as String;
    expect(name, startsWith('camstead-living-room-'));
    expect(name, endsWith('.jpg'));
    // Share leaves the sheet open (only a saved Download closes it).
    Navigator.of(tester.element(share)).pop();
    await pumpFor(tester, const Duration(milliseconds: 800));
    await scrollToTop(tester);
    await tapOn(tester, find.byKey(const Key('live.back')));
    await pumpFor(tester, const Duration(seconds: 1));

    await openLive(tester, yard);
    final light = find.byKey(const Key('live.light'));
    await waitFor(tester, light);
    await waitUntil(
      tester,
      'the light state',
      () => tester.widget<CsSwitchRow>(light).onChanged != null,
    );
    expect(tester.widget<CsSwitchRow>(light).value, isFalse);
    await tapOn(tester, light);
    await waitUntil(
      tester,
      'light on',
      () => tester.widget<CsSwitchRow>(light).value,
    );
    await tapOn(tester, light);
    await waitUntil(
      tester,
      'light off',
      () => !tester.widget<CsSwitchRow>(light).value,
    );
    expect(
      [
        for (final c in hub.commands)
          if (c.$2 is LightRequest) (c.$1, (c.$2 as LightRequest).on),
      ],
      [(yard, true), (yard, false)],
    );
    result('snapshot: shared $name; yard light on and off');
  });

  testWidgets('clip rename and share', (tester) async {
    final (hub, sharer) = await start(tester);
    GetIt.I<GoRouter>().go(AppRoutes.history);
    await waitFor(tester, find.byKey(const Key('history.list')));
    final clips = (await hub.clips()).valueOrNull!.clips;
    final clip = clips.firstWhere((c) => !c.recording);
    await tapOn(tester, find.byKey(Key('clip.${clip.id}')));
    await waitFor(tester, find.byKey(const Key('clip.scrubber')));

    // Spaces around a title are dropped.
    await tapOn(tester, find.byKey(const Key('clip.rename')));
    await waitFor(tester, find.byKey(const Key('clip.renameField')));
    await tester.enterText(
      find.byKey(const Key('clip.renameField')),
      '  Parcel at the door  ',
    );
    await tapOn(tester, find.byKey(const Key('clip.renameSave')));
    await waitFor(tester, find.text(l.historyRenamedToast));
    await waitFor(
      tester,
      find.descendant(
        of: find.byType(AppBar),
        matching: find.text('Parcel at the door'),
      ),
    );
    expect((await hub.clip(clip.id)).valueOrNull!.title, 'Parcel at the door');
    await shot(tester, '19_clip_renamed');

    // Share once the video is here: the system sheet gets the file.
    final share = find.byKey(const Key('clip.share'));
    await waitUntil(
      tester,
      'share ready',
      () => tester.widget<ClipActionButton>(share).onTap != null,
    );
    await tapOn(tester, share);
    await waitUntil(tester, 'a shared clip', () => sharer.shared.isNotEmpty);
    expect(sharer.shared.single, 'camstead-${clip.id}.mp4');

    // An empty title goes back to what was seen.
    await tapOn(tester, find.byKey(const Key('clip.rename')));
    await waitFor(tester, find.byKey(const Key('clip.renameField')));
    await tester.enterText(find.byKey(const Key('clip.renameField')), '');
    await tapOn(tester, find.byKey(const Key('clip.renameSave')));
    await waitUntil(
      tester,
      'title cleared',
      () => find
          .descendant(
            of: find.byType(AppBar),
            matching: find.text('Parcel at the door'),
          )
          .evaluate()
          .isEmpty,
    );
    expect((await hub.clip(clip.id)).valueOrNull!.title, isNull);
    result(
      'clip: renamed (trimmed), shared ${sharer.shared.single}, title cleared',
    );
  });

  testWidgets('invite a guest', (tester) async {
    final (_, sharer) = await start(tester);
    GetIt.I<GoRouter>().go(AppRoutes.settings);
    await tapOn(tester, find.byKey(const Key('settings.hub')));
    await reveal(tester, find.byKey(const Key('hub.invite')));
    await tapOn(tester, find.byKey(const Key('hub.invite')));
    // Role first; the cameras are behind "Choose cameras" and Create is
    // pinned at the bottom (finding 27).
    await waitFor(tester, find.byKey(const Key('access.role.guest')));
    await pumpFor(tester, const Duration(milliseconds: 600));

    await tapOn(tester, find.byKey(const Key('access.role.guest')));
    await tapOn(tester, find.byKey(const Key('access.chooseCameras')));
    await tapOn(tester, find.byKey(const Key('access.all')));
    // Nothing picked: no link.
    CsButton create() =>
        tester.widget<CsButton>(find.byKey(const Key('invite.create')));
    expect(create().onPressed, isNull, reason: 'no camera picked');
    await reveal(tester, find.byKey(const Key('access.camera.$yard')));
    await tapOn(tester, find.byKey(const Key('access.camera.$yard')));
    await reveal(tester, find.byKey(const Key('invite.camerasDone')));
    await tapOn(tester, find.byKey(const Key('invite.camerasDone')));
    expect(create().onPressed, isNotNull);
    await tapOn(tester, find.byKey(const Key('invite.create')));
    await waitFor(tester, find.byKey(const Key('invite.qr')));
    expect(find.byKey(const Key('invite.expires')), findsOneWidget);
    await shot(tester, '20_invite_qr');
    await tapOn(tester, find.byKey(const Key('invite.share')));
    await waitUntil(tester, 'a shared link', () => sharer.shared.isNotEmpty);
    expect(sharer.shared.single, startsWith('camstead://pair?'));
    // "New link" goes back to the form.
    await tapOn(tester, find.byKey(const Key('invite.another')));
    await waitFor(tester, find.byKey(const Key('access.role.guest')));
    expect(find.byKey(const Key('invite.qr')), findsNothing);
    await reveal(tester, find.byKey(const Key('invite.create')));
    result(
      'invite: guest for the Backyard, blocked with no camera, QR shown, link shared',
    );
  });

  testWidgets('Home & Away schedule rule', (tester) async {
    final (hub, _) = await start(tester);
    GetIt.I<GoRouter>().go(AppRoutes.settings);
    await tapOn(tester, find.byKey(const Key('settings.homeAway')));
    await waitFor(tester, find.byKey(const Key('homeAway.rule.1')));
    expect(find.byKey(const Key('homeAway.rule.2')), findsNothing);
    await pumpFor(tester, const Duration(milliseconds: 600));

    await tapOn(tester, find.byKey(const Key('homeAway.addRule')));
    await waitFor(tester, find.byKey(const Key('rule.save')));
    await pumpFor(tester, const Duration(milliseconds: 600));
    CsButton save() =>
        tester.widget<CsButton>(find.byKey(const Key('rule.save')));
    // No days: nothing to save.
    for (final d in ['mon', 'tue', 'wed', 'thu', 'fri']) {
      await tapOn(tester, find.byKey(Key('rule.day.$d')));
    }
    expect(save().onPressed, isNull, reason: 'a rule needs a day');
    await shot(tester, '21_rule_no_days');
    for (final d in ['sat', 'sun']) {
      await tapOn(tester, find.byKey(Key('rule.day.$d')));
    }
    await tapOn(tester, find.byKey(const Key('rule.mode.home')));
    expect(save().onPressed, isNotNull);
    await tapOn(tester, find.byKey(const Key('rule.save')));
    await waitFor(tester, find.byKey(const Key('homeAway.rule.2')));
    var rules = (await hub.automation()).valueOrNull!.schedule;
    expect(rules, hasLength(3));
    expect(rules.last.days, unorderedEquals([Weekday.sat, Weekday.sun]));
    expect(rules.last.mode, HubMode.home);

    await pumpFor(tester, const Duration(seconds: 1));
    await tapOn(tester, find.byKey(const Key('homeAway.rule.2')));
    final delete = find.byKey(const Key('rule.delete'));
    await waitFor(tester, delete);
    await pumpFor(tester, const Duration(milliseconds: 800));
    await tapOn(tester, delete);
    await waitUntil(
      tester,
      'the rule gone',
      () => find.byKey(const Key('homeAway.rule.2')).evaluate().isEmpty,
    );
    rules = (await hub.automation()).valueOrNull!.schedule;
    expect(rules, hasLength(2));
    result(
      'Home & Away: a rule needs a day; weekend Home rule added, then deleted',
    );
  });

  testWidgets('clip storage folder', (tester) async {
    final (hub, _) = await start(tester);
    GetIt.I<GoRouter>().go(AppRoutes.settings);
    await tapOn(tester, find.byKey(const Key('settings.storage')));
    await waitFor(tester, find.byKey(const Key('storage.path')));
    await pumpFor(tester, const Duration(milliseconds: 600));
    CsButton save() =>
        tester.widget<CsButton>(find.byKey(const Key('storage.save')));

    Future<void> setPath(String path) async {
      await tapOn(tester, find.byKey(const Key('storage.path')));
      await waitFor(tester, find.byKey(const Key('storage.pathField')));
      await tester.enterText(find.byKey(const Key('storage.pathField')), path);
      await tapOn(tester, find.byKey(const Key('storage.fieldDone')));
      await pumpFor(tester, const Duration(milliseconds: 600));
    }

    // A place the hub can't write to: refused, nothing saved.
    await setPath('backup');
    await reveal(tester, find.byKey(const Key('storage.save')));
    await tapOn(tester, find.byKey(const Key('storage.save')));
    await waitFor(tester, find.text(l.settingsStorageUnreachable));
    await reveal(tester, find.byKey(const Key('storage.problem')));
    await shot(tester, '22_storage_unreachable');
    expect(
      (await hub.storageTarget()).valueOrNull!.target,
      const FolderTarget(path: '/mnt/nas/camstead'),
    );

    // A folder it can: saved, copies waiting.
    await tester.ensureVisible(find.byKey(const Key('storage.path')));
    await pumpFor(tester, const Duration(milliseconds: 400));
    await setPath('/mnt/backup/camstead');
    await reveal(tester, find.byKey(const Key('storage.save')));
    await tapOn(tester, find.byKey(const Key('storage.save')));
    await waitFor(tester, find.text(l.settingsStorageSaved));
    await reveal(tester, find.byKey(const Key('storage.waiting')));
    expect(find.byKey(const Key('storage.problem')), findsNothing);
    expect(save().onPressed, isNull, reason: 'nothing left to save');
    await shot(tester, '23_storage_saved');
    expect(
      (await hub.storageTarget()).valueOrNull!.target,
      const FolderTarget(path: '/mnt/backup/camstead'),
    );
    result('clip storage: "backup" refused, /mnt/backup/camstead saved');
  });

  testWidgets('camera rename', (tester) async {
    final (hub, _) = await start(tester);
    final router = GetIt.I<GoRouter>()..go(AppRoutes.settings);
    await tapOn(tester, find.byKey(const Key('settings.cameras')));
    final row = find.byKey(const Key('manage.$living'));

    Future<void> rename(String name) async {
      // The row opens the camera's settings, where its name is the first
      // row (8ecf65c).
      await tapOn(tester, row);
      await tapOn(tester, find.byKey(const Key('cameraSettings.name')));
      await waitFor(tester, find.byKey(const Key('camera.nameField')));
      await tester.enterText(find.byKey(const Key('camera.nameField')), name);
      await tapOn(tester, find.byKey(const Key('camera.nameSave')));
      await pumpFor(tester, const Duration(seconds: 1));
      // Back to Settings → Cameras, which reads the list again.
      await tester.pageBack();
      await pumpFor(tester, const Duration(seconds: 1));
    }

    // A blank name changes nothing.
    await rename('   ');
    expect(tester.widget<CsRow>(row).title, 'Living Room');
    expect((await hub.camera(living)).valueOrNull!.name, 'Living Room');

    await rename('  Lounge ');
    await waitUntil(
      tester,
      'the new name',
      () => tester.widget<CsRow>(row).title == 'Lounge',
    );
    await shot(tester, '24_camera_renamed');
    router.go(AppRoutes.cameras);
    await waitFor(
      tester,
      find.descendant(
        of: find.byKey(const Key('camera.$living')),
        matching: find.text('Lounge'),
      ),
    );
    expect((await hub.camera(living)).valueOrNull!.name, 'Lounge');
    result('camera rename: blank ignored, "Lounge" on settings and the grid');
  });
}
