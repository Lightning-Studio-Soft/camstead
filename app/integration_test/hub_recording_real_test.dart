import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/export_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/day_bar.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/timeline_view.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:video_player/video_player.dart';

import 'real_camera_support.dart';
import 'support.dart';

/// Recording to the hub inside the app ("Record to this phone", ADR 0036)
/// on a real Reolink camera, then History → Day, export and Download
/// (ADR 0040; see real_camera_support.dart for the defines):
/// 1. Camera settings → Record to this phone → 24/7, with sound, for a
///    whole wall-clock minute and a bit (about two minutes), then back to
///    events;
/// 2. History → Day: the run on the day; a tap on it plays it, the video
///    moving, with the minute's sound track and the player's volume;
/// 3. Export from that whole minute to the run's end (about a minute):
///    prepared on the hub, downloaded, "With sound", then Download to
///    Photos (the QA script counts the Simulator's Photos library before
///    and after).
/// Nothing is written to the camera: the recording lives in the hub inside
/// the app, and the export's hub copy goes when the sheet closes.
/// Checks that don't stop the journey are collected and asserted at the
/// end, so one run reports them all.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Phone only, a real camera: 24/7, Day, export, Download', (
    tester,
  ) async {
    final problems = <String>[];
    void check(String what, {required bool ok}) {
      if (!ok) problems.add(what);
      result('${ok ? 'ok' : 'PROBLEM'}: $what');
    }

    final id = await phoneOnlyWithCamera(tester);
    await openCameraSettings(tester);
    await openRow(
      tester,
      'cameraSettings.hubRecording',
      find.byKey(const Key('hubRecording.record.continuous')),
    );
    final found = (await hub.localRecording(id)).valueOrNull!;
    result(
      'as found: ${found.plan.record.name}, ${found.plan.stream.name}, '
      'audio ${found.plan.audio}; camera sends audio '
      '${found.audio?.available}, follows its Record audio '
      '${found.audio?.followsCamera}; single stream ${found.singleStream}',
    );
    await shot(tester, 'rec_01_record_to_phone');

    // 1. 24/7 for a whole minute and a bit.
    await tapOn(
      tester,
      find.byKey(const Key('hubRecording.record.continuous')),
    );
    final pressed = DateTime.now();
    var capturing = false;
    for (var i = 0; i < 60 && !capturing; i++) {
      await pumpFor(tester, const Duration(milliseconds: 500));
      capturing =
          (await hub.localRecording(id)).valueOrNull?.status.capturing ?? false;
    }
    expect(capturing, isTrue, reason: 'the hub records the camera');
    result(
      'capturing ${DateTime.now().difference(pressed).inMilliseconds} ms '
      'after 24/7 was picked',
    );
    final audio = find.byKey(const Key('hubRecording.audio'));
    if (audio.evaluate().isNotEmpty) {
      final row = tester.widget<CsSwitchRow>(audio);
      result('Record audio: ${row.value ? 'on' : 'off'} ("${row.subtitle}")');
    }
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'rec_02_continuous');

    // A whole wall-clock minute at least 45 s in, and 65 s past it: two
    // to three minutes of 24/7.
    final s0 = pressed.add(const Duration(seconds: 45));
    final minute = DateTime(
      s0.year,
      s0.month,
      s0.day,
      s0.hour,
      s0.minute,
    ).add(const Duration(minutes: 1));
    final stopAt = minute.add(const Duration(seconds: 65));
    var shotMid = false;
    while (DateTime.now().isBefore(stopAt)) {
      await pumpFor(tester, const Duration(seconds: 2));
      if (!shotMid && DateTime.now().isAfter(minute)) {
        shotMid = true;
        await shot(tester, 'rec_03_recording');
        // It used to say "Waiting for the schedule" from the save's answer.
        check(
          'the page follows the recording: '
          '"${l10n.hubRecordingStatusCapturing}"',
          ok: find.text(l10n.hubRecordingStatusCapturing).evaluate().isNotEmpty,
        );
      }
    }
    await tapOn(tester, find.byKey(const Key('hubRecording.record.events')));
    var plan = (await hub.localRecording(id)).valueOrNull!;
    for (var i = 0; i < 20 && plan.plan.record != LocalRecord.events; i++) {
      await pumpFor(tester, const Duration(milliseconds: 500));
      plan = (await hub.localRecording(id)).valueOrNull!;
    }
    expect(plan.plan.record, LocalRecord.events);
    result(
      '24/7 for ${DateTime.now().difference(pressed).inSeconds} s, then back '
      'to events: ${plan.status.segments} minutes stored, '
      '${plan.status.bytes} bytes',
    );
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'rec_04_back_to_events');
    await back(tester);
    await back(tester);

    // 2. History → Day.
    await tester.tap(find.byKey(const Key('tab.history')));
    await waitFor(tester, find.byKey(const Key('history.mode.timeline')));
    await tester.tap(find.byKey(const Key('history.mode.timeline')));
    await waitFor(
      tester,
      find.byType(TimelineView),
      timeout: const Duration(seconds: 30),
    );
    final tl = tester.element(find.byType(TimelineView)).read<TimelineCubit>();
    await waitUntil(
      tester,
      'the day with the card',
      () =>
          tl.state.timeline != null &&
          !tl.state.loading &&
          !tl.state.loadingCard,
      timeout: const Duration(seconds: 90),
    );
    final day = tl.state.timeline!;
    final runs = day.items.whereType<TimelineContinuous>().toList();
    result(
      'Day: ${day.items.length} items, ${runs.length} 24/7 run(s); sources '
      'hub ${day.sources.hub.name}, card ${day.sources.sd.name}, '
      'cloud ${day.sources.cloud.name}',
    );
    expect(runs, isNotEmpty, reason: 'the run is on the day');
    final run = runs.last;
    final runLength = run.end.difference(run.start);
    result(
      'the run: ${run.start.toLocal()} to ${run.end.toLocal()} '
      '(${runLength.inSeconds} s)',
    );
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'day_01_the_run');

    // A tap on the run, where a finger would put it.
    final mid = run.start.add(runLength ~/ 2);
    final bar = tester.getRect(find.byKey(const Key('timeline.bar')));
    final f =
        mid.difference(day.from).inMilliseconds /
        day.to.difference(day.from).inMilliseconds;
    await tester.tapAt(
      Offset(bar.left + f * bar.width, bar.top + DayBar.laneHeight / 2),
    );
    await waitUntil(
      tester,
      'something to play',
      () => tl.state.playing != null,
      timeout: const Duration(seconds: 10),
    );
    final picked = tl.state.playing;
    result(
      'a tap at ${(f * bar.width).toStringAsFixed(1)} of '
      '${bar.width.toStringAsFixed(0)} px picked ${picked.runtimeType}'
      ' (the run is ${(runLength.inMilliseconds / day.to.difference(day.from).inMilliseconds * bar.width).toStringAsFixed(2)} px wide)',
    );
    if (picked is! TimelineContinuous) {
      result('so the run is played from the cubit, as a tap on it would');
      await tl.playAt(mid);
    }
    await waitUntil(
      tester,
      'the minute downloaded',
      () => tl.state.source != null,
      timeout: const Duration(seconds: 60),
    );
    await waitFor(tester, find.byType(VideoPlayer));
    final video = tester.widget<VideoPlayer>(find.byType(VideoPlayer));
    final p0 = video.controller.value.position;
    await pumpFor(tester, const Duration(seconds: 3));
    final p1 = video.controller.value.position;
    check(
      'the Day player plays the run (${p0.inMilliseconds} -> ${p1.inMilliseconds} ms)',
      ok: p1 - p0 > const Duration(seconds: 1),
    );
    final file = switch (tl.state.source) {
      ClipFile(:final path) => File(path),
      _ => null,
    };
    check(
      'the minute playing has a sound track (mp4a)',
      ok: file != null && _hasSound(file.readAsBytesSync()),
    );
    check(
      'the Day player plays its sound (volume ${video.controller.value.volume})',
      ok: video.controller.value.volume > 0,
    );
    await shot(tester, 'day_02_playing');

    // 3. Export from the whole minute to the run's end.
    await tl.playAt(minute.add(const Duration(seconds: 1)));
    await waitUntil(
      tester,
      'the playhead in the run',
      () => tl.state.source != null,
      timeout: const Duration(seconds: 60),
    );
    final exportButton = find.byKey(const Key('timeline.export'));
    await waitFor(tester, exportButton);
    await tapOn(tester, exportButton);
    await waitFor(tester, find.byKey(const Key('export.sheet')));
    String rowValue(String key) =>
        tester.widget<CsRow>(find.byKey(Key(key))).value ?? '';
    result(
      'export: from ${rowValue('export.from')} to ${rowValue('export.to')}, '
      '${rowValue('export.length')}',
    );
    await shot(tester, 'exp_01_pick');
    final exportCubit = tester
        .element(find.byKey(const Key('export.sheet')))
        .read<ExportCubit>();
    await tapOn(tester, find.byKey(const Key('export.start')));
    await waitFor(
      tester,
      find.byKey(const Key('export.ready')),
      timeout: const Duration(seconds: 120),
      onTimeout: () => result('export: ${exportCubit.state.phase.name}'),
    );
    final made = exportCubit.state.export!;
    result(
      'export ready: ${made.durationMs} ms, ${made.sizeBytes} bytes, '
      'audio ${made.audio}, skipped ${made.skippedMs} ms',
    );
    check(
      'the export says "${l10n.clipExportWithSound}"',
      ok: find
          .descendant(
            of: find.byKey(const Key('export.ready')),
            matching: find.textContaining(l10n.clipExportWithSound),
          )
          .evaluate()
          .isNotEmpty,
    );
    final exported = switch (exportCubit.state.source) {
      ClipFile(:final path) => File(path),
      _ => null,
    };
    check(
      'the downloaded export is whole and has a sound track',
      ok:
          exported != null &&
          exported.lengthSync() == made.sizeBytes &&
          _hasSound(exported.readAsBytesSync()),
    );
    await shot(tester, 'exp_02_ready');

    await tapOn(tester, find.byKey(const Key('export.download')));
    final outcomes = [
      l10n.mediaSaveSavedPhotos,
      l10n.mediaSaveDenied,
      l10n.mediaSaveNoSpace,
      l10n.mediaSaveUnsupported,
      l10n.mediaSaveFailed,
    ];
    String? said;
    await waitUntil(tester, 'the download to Photos', () {
      said = outcomes
          .where((o) => find.text(o).evaluate().isNotEmpty)
          .firstOrNull;
      return said != null;
    }, timeout: const Duration(seconds: 60));
    await shot(tester, 'exp_03_downloaded', before: Duration.zero);
    check('Download: "$said"', ok: said == l10n.mediaSaveSavedPhotos);
    // The sheet closes; its cubit deletes the hub's copy.
    await tester.tapAt(const Offset(20, 120));
    await pumpFor(tester, const Duration(seconds: 2));

    expect(problems, isEmpty);
  });
}

/// An MP4 with an AAC track carries an `mp4a` sample entry.
bool _hasSound(Uint8List bytes) {
  const tag = [0x6d, 0x70, 0x34, 0x61]; // mp4a
  for (var i = 0; i + 4 <= bytes.length; i++) {
    if (bytes[i] == tag[0] &&
        bytes[i + 1] == tag[1] &&
        bytes[i + 2] == tag[2] &&
        bytes[i + 3] == tag[3]) {
      return true;
    }
  }
  return false;
}
