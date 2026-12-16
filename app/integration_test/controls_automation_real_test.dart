import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'real_camera_support.dart';
import 'support.dart';

/// PTZ presets, an automation and a time lapse on a real Reolink camera in
/// Phone only (see real_camera_support.dart for the defines):
/// 1. live view: a preset saved where the camera looks, a short turn
///    right, the preset's chip back to it, then deleted in Pan and tilt
///    (Presets → Edit). The camera ends where it started;
/// 2. Settings → Automations: Blank, then a push and a webhook to a port
///    nothing listens on; Test (it saves first) shows each step's
///    outcome; then the rule is deleted. No loud step: no siren, no light;
/// 3. Camera settings → Time lapse: every 5 s, started, a minute or so,
///    stopped; the clip is in History as a time lapse.
/// Only step 1 writes to the camera (a preset, then removed); the rule
/// and the time lapse live in the hub inside the app.
const _webhook = 'http://127.0.0.1:9/camstead-qa';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Phone only, a real camera: preset, automation, time lapse', (
    tester,
  ) async {
    final id = await phoneOnlyWithCamera(tester);

    // 1. A preset from live view.
    final before = (await hub.ptzPresets(id)).valueOrNull!;
    result('presets as found: ${before.presets.length}');
    expect(before.presets, isEmpty, reason: 'the journey starts with none');
    await tester.tap(find.byType(CameraTile).first);
    await waitFor(
      tester,
      find.text('Live · Standard'),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    // No drags on this page (the joystick turns the camera, the siren is
    // a hold): ensureVisible scrolls without touching it.
    final add = find.byKey(const Key('live.preset.add'));
    await waitFor(tester, add, timeout: const Duration(seconds: 30));
    await tester.ensureVisible(add);
    await pumpFor(tester, const Duration(milliseconds: 500));
    await tester.tap(add.hitTestable());
    await waitFor(tester, find.byKey(const Key('ptz.presetName')));
    await tester.enterText(find.byKey(const Key('ptz.presetName')), 'QA here');
    await tester.tap(find.byKey(const Key('ptz.presetName.save')));
    await waitFor(
      tester,
      find.text(l10n.ptzPresetSaved),
      timeout: const Duration(seconds: 30),
    );
    final saved = (await hub.ptzPresets(id)).valueOrNull!.presets;
    expect(saved, hasLength(1));
    final preset = saved.single;
    final chip = find.byKey(Key('live.preset.${preset.id}'));
    await waitFor(tester, chip);
    await shot(tester, 'ptz_01_preset_saved');
    result('preset saved: "${preset.name}" (${preset.id})');

    // A short turn right.
    await openControls(tester);
    final joystick = find.byKey(const Key('live.joystick'));
    await tester.ensureVisible(joystick);
    await pumpFor(tester, const Duration(milliseconds: 500));
    final g = await tester.startGesture(tester.getCenter(joystick));
    await g.moveBy(const Offset(60, 0));
    await pumpFor(tester, const Duration(milliseconds: 1500));
    await g.up();
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'ptz_02_turned');
    result('turned right for 1.5 s');

    // Back to the preset.
    await tester.ensureVisible(chip);
    await pumpFor(tester, const Duration(milliseconds: 500));
    await tester.tap(chip.hitTestable());
    await pumpFor(tester, const Duration(seconds: 8));
    await shot(tester, 'ptz_03_back_at_preset');
    result("went to the preset (the camera's position is read after the run)");

    // Deleted in Pan and tilt (Presets → Edit).
    final edit = find.byKey(const Key('live.presets.edit'));
    await tester.ensureVisible(edit);
    await pumpFor(tester, const Duration(milliseconds: 500));
    await tester.tap(edit.hitTestable());
    final row = find.byKey(Key('ptz.preset.${preset.id}'));
    await waitFor(tester, row, timeout: const Duration(seconds: 30));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'ptz_04_pan_and_tilt');
    await tapOn(tester, row);
    await tapOn(tester, find.byKey(const Key('ptz.preset.delete')));
    await tapOn(tester, find.byKey(const Key('ptz.preset.deleteConfirm')));
    await waitFor(
      tester,
      find.byKey(const Key('ptz.presets.empty')),
      timeout: const Duration(seconds: 30),
    );
    final after = (await hub.ptzPresets(id)).valueOrNull!;
    expect(after.presets, isEmpty);
    result('preset deleted: ${after.presets.length} left');
    await back(tester);
    await scrollToTop(tester);
    await tester.tap(find.byKey(const Key('live.back')).hitTestable());
    await pumpFor(tester, const Duration(seconds: 2));

    // 2. An automation: Blank, a push and a webhook, Test, deleted.
    await tester.tap(find.byKey(const Key('tab.settings')));
    await pumpFor(tester, const Duration(seconds: 1));
    final automations = find.byKey(const Key('settings.automations'));
    await reveal(tester, automations);
    await tester.tap(automations.hitTestable());
    await waitFor(
      tester,
      find.byKey(const Key('automations.addEmpty')),
      timeout: const Duration(seconds: 30),
    );
    await shot(tester, 'auto_01_empty');
    await tapOn(tester, find.byKey(const Key('automations.addEmpty')));
    await tapOn(tester, find.byKey(const Key('automations.template.blank')));
    await waitFor(tester, find.byKey(const Key('automations.edit')));
    await pumpFor(tester, const Duration(seconds: 1));

    final addStep = find.byKey(const Key('automations.addStep'));
    await reveal(tester, addStep);
    await tester.tap(addStep.hitTestable());
    await tapOn(tester, find.byKey(const Key('automations.addStep.push')));
    await reveal(tester, addStep);
    await tester.tap(addStep.hitTestable());
    await tapOn(tester, find.byKey(const Key('automations.addStep.webhook')));
    await tapOn(tester, find.byKey(const Key('automations.webhookUrl')));
    await waitFor(tester, find.byKey(const Key('automations.webhookUrlField')));
    await tester.enterText(
      find.byKey(const Key('automations.webhookUrlField')),
      _webhook,
    );
    await tapOn(tester, find.byKey(const Key('automations.textDone')));
    await tapOn(tester, find.byKey(const Key('automations.stepDone')));
    await pumpFor(tester, const Duration(seconds: 1));

    final cubit = tester
        .element(find.byKey(const Key('automations.edit')))
        .read<AutomationEditCubit>();
    final kinds = [for (final s in cubit.state.draft.actions) s.action.kind];
    result('rule "${cubit.state.draft.name}": steps ${kinds.join(', ')}');
    expect(kinds, ['push', 'webhook'], reason: 'nothing loud');
    final step = cubit.state.draft.actions.last.action;
    expect(step, isA<WebhookAction>());
    expect((step as WebhookAction).url, _webhook);
    await reveal(tester, find.byKey(const Key('automations.test')));
    await shot(tester, 'auto_02_rule');

    await tester.tap(find.byKey(const Key('automations.test')).hitTestable());
    await waitFor(
      tester,
      find.byKey(const Key('automations.resultsDone')),
      timeout: const Duration(seconds: 60),
    );
    await pumpFor(tester, const Duration(seconds: 1));
    final run = cubit.state.lastRun!;
    for (final r in run.results) {
      result(
        'test: ${r.action} ${r.outcome.name}'
        '${r.reason == null ? '' : ' (${r.reason})'}',
      );
    }
    result(
      'test run: cause ${run.cause.runtimeType}, ok ${run.ok}; saved as ${cubit.state.id}',
    );
    expect(run.results.map((r) => r.action), ['push', 'webhook']);
    await shot(tester, 'auto_03_test_results');
    await tapOn(tester, find.byKey(const Key('automations.resultsDone')));

    final delete = find.byKey(const Key('automations.delete'));
    await reveal(tester, delete);
    await tester.tap(delete.hitTestable());
    await tapOn(tester, find.byKey(const Key('automations.deleteConfirm')));
    await waitFor(
      tester,
      find.byKey(const Key('automations.addEmpty')),
      timeout: const Duration(seconds: 30),
    );
    final left = (await hub.automations()).valueOrNull!;
    expect(left.automations, isEmpty);
    result('rule deleted: ${left.automations.length} left');
    await back(tester);
    await tester.tap(find.byKey(const Key('tab.cameras')));
    // Leaving the shell and coming straight back breaks the next route.
    await pumpFor(tester, const Duration(seconds: 2));

    // 3. A time lapse: every 5 s for about a minute.
    await openCameraSettings(tester);
    await openRow(
      tester,
      'cameraSettings.timelapse',
      find.byKey(const Key('timelapse.start')),
    );
    await tapOn(tester, find.byKey(const Key('timelapse.interval.5')));
    await pumpFor(tester, const Duration(seconds: 2));
    await tapOn(tester, find.byKey(const Key('timelapse.span.10')));
    await pumpFor(tester, const Duration(seconds: 2));
    final started = DateTime.now();
    await tapOn(tester, find.byKey(const Key('timelapse.start')));
    await waitFor(
      tester,
      find.byKey(const Key('timelapse.stop')),
      timeout: const Duration(seconds: 30),
    );
    final running = (await hub.timelapse(id)).valueOrNull!.running!;
    result(
      'time lapse started: every '
      '${(await hub.timelapse(id)).valueOrNull!.settings.intervalSeconds} s',
    );
    await pumpFor(tester, const Duration(seconds: 30));
    await shot(tester, 'tl_01_running');
    // The page follows it (it used to stay at "Waiting for video · 0
    // frames" from the start's answer).
    final progress = tester
        .widget<Text>(find.byKey(const Key('timelapse.progress')))
        .data!;
    final shownFrames = int.parse(progress.split(' ').first);
    result(
      'the page 30 s in: '
      '"${find.text(l10n.timelapseRunning).evaluate().isEmpty ? l10n.timelapseWaiting : l10n.timelapseRunning}", '
      '"$progress"',
    );
    expect(find.text(l10n.timelapseRunning), findsOneWidget);
    expect(shownFrames, greaterThan(2));
    while (DateTime.now().difference(started) < const Duration(seconds: 70)) {
      await pumpFor(tester, const Duration(seconds: 2));
    }
    final frames = (await hub.timelapse(id)).valueOrNull?.running?.frames;
    await tapOn(tester, find.byKey(const Key('timelapse.stop')));
    await waitFor(
      tester,
      find.byKey(const Key('timelapse.start')),
      timeout: const Duration(seconds: 30),
    );
    result(
      'time lapse stopped after '
      '${DateTime.now().difference(started).inSeconds} s, $frames frames',
    );
    var clip = (await hub.clip(running.clipId)).valueOrNull;
    for (var i = 0; i < 20 && (clip == null || clip.recording); i++) {
      await pumpFor(tester, const Duration(seconds: 1));
      clip = (await hub.clip(running.clipId)).valueOrNull;
    }
    expect(clip, isNotNull);
    expect(clip!.timelapse, isTrue);
    result(
      'its clip: timelapse ${clip.timelapse}, ${clip.durationMs} ms, '
      '${clip.sizeBytes} bytes, kept ${clip.kept}',
    );
    await shot(tester, 'tl_02_stopped');
    await back(tester);
    await back(tester);

    // In History, labelled.
    await tester.tap(find.byKey(const Key('tab.history')));
    await waitFor(tester, find.byKey(const Key('history.list')));
    final card = find.byKey(Key('clip.${clip.id}'));
    await waitFor(tester, card, timeout: const Duration(seconds: 30));
    expect(
      find.descendant(of: card, matching: find.text(l10n.timelapseClip)),
      findsWidgets,
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'tl_03_history');
    result('in History: "${l10n.timelapseClip}"');
  });
}
