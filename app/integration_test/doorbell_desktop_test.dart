import 'dart:async';

import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/links/incoming_links.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// A real Reolink doorbell in the Linux desktop app
/// (docs/qa/2026-12-05-v1/reolink-doorbell/desktop.sh): the app joins a
/// hub that already has the doorbell (added through the hub's API, so the
/// app's Add camera never tries Reolink's factory login on it), approved as
/// an admin by the host. Then: the doorbell in the camera list, Add camera
/// listing it as added, live view and what its controls offer, its
/// settings, its sounds. It only looks: nothing is tapped that changes the
/// doorbell or makes a sound at the door (talk, siren, chime, light).
/// Screens show a real home: the shots go to a private/ folder.
const pairUri = String.fromEnvironment('PAIR_URI');
const camHost = String.fromEnvironment('CAM_HOST');

/// Off unless asked for: the chime's visitor tune set to Piano
/// key and back to City bird through the Sounds screen (a write plays
/// nothing; never a test ring).
const changeTune = bool.fromEnvironment('CHANGE_TUNE');

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

/// The `prefix` keys built now, as strings.
Set<String> keysNow(String prefix) => find
    .byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith(prefix),
    )
    .evaluate()
    .map((e) => (e.widget.key! as ValueKey<String>).value)
    .toSet();

/// The texts on screen now.
List<String> textsNow() => find
    .byType(Text)
    .evaluate()
    .map((e) => (e.widget as Text).data)
    .whereType<String>()
    .where((t) => t.trim().isNotEmpty)
    .toList();

/// Scrolls the screen's first list to its end, gathering the `prefix` keys
/// and the texts it builds on the way.
Future<(Set<String>, List<String>)> gather(
  WidgetTester tester,
  String prefix,
  String shotName,
) async {
  final keys = <String>{...keysNow(prefix)};
  final texts = <String>[...textsNow()];
  await shot(tester, '${shotName}_1');
  for (var i = 2; i <= 10; i++) {
    final list = find.byType(Scrollable);
    if (list.evaluate().isEmpty) break;
    final before = Set.of(keys)..addAll(texts);
    await tester.drag(list.first, const Offset(0, -500));
    await pumpFor(tester, const Duration(milliseconds: 800));
    keys.addAll(keysNow(prefix));
    for (final t in textsNow()) {
      if (!texts.contains(t)) texts.add(t);
    }
    if ((Set.of(keys)..addAll(texts)).length == before.length) break;
    if (i <= 4) await shot(tester, '${shotName}_$i');
  }
  return (keys, texts);
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'the doorbell in the desktop app: list, live, settings, sounds',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      expect(pairUri, startsWith('camstead://pair?'));
      expect(camHost, isNotEmpty);
      await launchApp(tester);
      final sessions = GetIt.I<HubSessions>();
      if (sessions.isDemo) await sessions.leaveDemo();
      final router = GetIt.I<GoRouter>()
        ..go(IncomingLinks.routeFor(Uri.parse(pairUri))!);
      await waitFor(tester, find.byKey(const Key('pair.submit')));
      await tester.tap(find.byKey(const Key('pair.submit')).first);
      await waitFor(
        tester,
        find.byKey(const Key('pair.waiting')),
        timeout: const Duration(seconds: 30),
      );
      debugPrint('CAMSTEAD_STEP waiting');
      await waitFor(
        tester,
        find.byKey(const Key('pair.open')),
        timeout: const Duration(minutes: 3),
      );
      await tester.tap(find.byKey(const Key('pair.open')));
      await finishAwaySetup(tester);
      await waitFor(tester, find.byKey(const Key('cameras.add')));

      final cams = (await sessions.require.cameras()).valueOrNull ?? const [];
      expect(cams, isNotEmpty, reason: 'the hub has the doorbell');
      final cam = cams.first;
      result(
        'cameras: ${cam.name} · ${cam.brand} · ${cam.model} · '
        '${cam.status.name}; talk ${cam.capabilities.talk}, '
        'siren ${cam.capabilities.siren}, light ${cam.capabilities.light}, '
        'audio ${cam.capabilities.audio}, '
        'detections ${cam.capabilities.detections}',
      );
      await waitFor(
        tester,
        find.textContaining(cam.name),
        timeout: const Duration(seconds: 20),
      );
      await pumpFor(tester, const Duration(seconds: 4));
      await shot(tester, '01_cameras');

      // Add camera: discovery lists it, as added.
      await tapOn(tester, find.byKey(const Key('cameras.add')));
      final found = find.byKey(const Key('add.device.$camHost'));
      final t0 = DateTime.now();
      await waitFor(tester, found, timeout: const Duration(seconds: 30));
      result(
        'discovery listed it after '
        '${DateTime.now().difference(t0).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 1));
      final row = find.descendant(of: found, matching: find.byType(Text));
      result(
        'its row: '
        '${row.evaluate().map((e) => (e.widget as Text).data).join(' | ')}',
      );
      await shot(tester, '02_discovered');
      router.pop();
      await pumpFor(tester, const Duration(seconds: 2));

      // Live view.
      await waitFor(tester, find.textContaining(cam.name));
      await tapOn(tester, find.textContaining(cam.name).first);
      final t1 = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 30),
      );
      result(
        'live (sub) in ${DateTime.now().difference(t1).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 6));
      await shot(tester, '03_live');
      await openControls(tester);
      await pumpFor(tester, const Duration(seconds: 1));
      result('live controls: ${(keysNow('live.').toList()..sort()).join(' ')}');
      await shot(tester, '04_live_controls');
      final (_, liveTexts) = await gather(tester, '', '05_live_page');
      result('live page says: ${liveTexts.join(' | ')}');

      // Its settings.
      unawaited(router.push('/camera/${Uri.encodeComponent(cam.id)}/settings'));
      await waitFor(
        tester,
        find.byKey(const Key('cameraSettings.hero')),
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 3));
      final (settingKeys, settingTexts) = await gather(
        tester,
        'cameraSettings.',
        '06_settings',
      );
      result('settings rows: ${(settingKeys.toList()..sort()).join(' ')}');
      result('settings say: ${settingTexts.join(' | ')}');
      router.pop();
      await pumpFor(tester, const Duration(seconds: 1));

      // Its sounds (volumes, the button's sound, tunes, chimes).
      unawaited(router.push('/camera/${Uri.encodeComponent(cam.id)}/sounds'));
      await waitFor(
        tester,
        find.byWidgetPredicate(
          (w) =>
              w.key == const Key('sounds.list') ||
              w.key == const Key('sounds.unsupported') ||
              w.key == const Key('sounds.failed'),
        ),
        timeout: const Duration(seconds: 40),
      );
      await pumpFor(tester, const Duration(seconds: 2));
      final (soundKeys, soundTexts) = await gather(
        tester,
        'sounds.',
        '07_sounds',
      );
      result('sounds rows: ${(soundKeys.toList()..sort()).join(' ')}');
      result('sounds say: ${soundTexts.join(' | ')}');
      if (!changeTune) return;

      // The visitor tune, from the picker, as the owner would.
      final hub = sessions.require;
      Future<String?> visitorTune() async {
        final s = (await hub.cameraSounds(cam.id)).valueOrNull;
        return s?.chimes.first.tunes
            .firstWhere((t) => t.kind == 'visitor')
            .tune;
      }

      final visitorRow = find.byWidgetPredicate(
        (w) =>
            w.key is ValueKey<String> &&
            (w.key! as ValueKey<String>).value.startsWith('sounds.chime.') &&
            (w.key! as ValueKey<String>).value.endsWith('.tune.visitor'),
      );
      result('visitor tune before: ${await visitorTune()}');
      for (final (tune, shotName) in const [
        ('pianokey', '08_tune_pianokey'),
        ('citybird', '09_tune_citybird'),
      ]) {
        await scrollToTop(tester);
        await reveal(tester, visitorRow);
        await tapOn(tester, visitorRow);
        final option = find.byKey(Key('sounds.option.$tune'));
        await waitFor(tester, option, timeout: const Duration(seconds: 10));
        await shot(tester, '${shotName}_sheet');
        final t = DateTime.now();
        await tapOn(tester, option);
        for (var i = 0; i < 60 && await visitorTune() != tune; i++) {
          await pumpFor(tester, const Duration(milliseconds: 500));
        }
        expect(await visitorTune(), tune);
        await pumpFor(tester, const Duration(seconds: 2));
        final shown = find
            .descendant(of: visitorRow, matching: find.byType(Text))
            .evaluate()
            .map((e) => (e.widget as Text).data)
            .join(' | ');
        result(
          'visitor tune set to $tune in '
          '${DateTime.now().difference(t).inMilliseconds} ms; the hub reads '
          '${await visitorTune()}; the row shows: $shown',
        );
        await shot(tester, shotName);
      }
    },
  );
}
