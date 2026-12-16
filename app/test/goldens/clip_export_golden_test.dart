import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/export_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/hub_recording_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/screens/hub_recording_screen.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/export_sheet.dart';
import 'package:camstead/features/live/presentation/widgets/snapshot_sheet.dart';
import 'package:camstead/features/recordings/presentation/cubit/recordings_cubit.dart';
import 'package:camstead/features/recordings/presentation/screens/recordings_screen.dart';
import 'package:camstead/features/sd_card/presentation/cubit/sd_schedule_cubit.dart';
import 'package:camstead/features/sd_card/presentation/screens/sd_schedule_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_video.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededExport extends ExportCubit {
  _SeededExport(super.hub, ExportSheetState s)
    : super(
        cameraId: DemoHub.livingId,
        from: s.from,
        to: s.to,
        earliest: s.earliest,
        latest: s.latest,
        sharer: RecordingSharer(),
      ) {
    emit(s);
  }
}

class _SeededSd extends SdScheduleCubit {
  _SeededSd(HubRepository hub, SdScheduleState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededRecordings extends RecordingsCubit {
  _SeededRecordings(super.hub, RecordingsState s)
    : super(cameraId: DemoHub.livingId, clock: testClock) {
    emit(s);
  }
}

class _SeededHubRecording extends HubRecordingCubit {
  _SeededHubRecording(super.hub, HubRecordingState s)
    : super(cameraId: DemoHub.livingId) {
    emit(s);
  }
}

Widget _sheet(String title, Widget child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, child: child),
          ),
        ),
      ),
    );
  },
);

/// Sound in the hub's video, exports of 24/7 video, downloads to the
/// gallery, and the card's week and HD files (2026-10-17), on demo data.
void main() {
  late FakeHubRepository hub;
  late SdSchedule card;
  late VideoExport ready;
  final local = testNow.toLocal();
  // The Living Room's afternoon of 24/7 video (the demo's run).
  final runStart = DateTime(local.year, local.month, local.day, 3, 20).toUtc();
  final from = DateTime(local.year, local.month, local.day, 14, 12).toUtc();
  final to = from.add(const Duration(minutes: 3));
  final snapshot = assetBytes(DemoHub.sceneAsset(DemoHub.livingId));

  ExportSheetState sheet(ExportPhase phase, {AppFailure? failure}) =>
      ExportSheetState(
        from: from,
        to: to,
        earliest: runStart,
        latest: testNow,
        phase: phase,
        export: phase == ExportPhase.ready ? ready : null,
        progress: phase == ExportPhase.downloading ? 0.45 : null,
        source: phase == ExportPhase.ready ? const ClipFile('x.mp4') : null,
        failure: failure,
      );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    hub = fakeHub();
    card = (await hub.sdSchedule(DemoHub.livingId)).valueOrNull!;
    ready = VideoExport(
      id: '0192a8f0-0000-7000-8000-0000000000e1',
      cameraId: DemoHub.livingId,
      state: ExportState.ready,
      from: from,
      to: to,
      startedAt: from.subtract(const Duration(milliseconds: 1068)),
      durationMs: 182000,
      sizeBytes: 1480211,
      segments: 4,
      skippedMs: 21922,
      audio: true,
      expiresAt: testNow.add(const Duration(hours: 1)),
    );
    FakeVideoPlatform.install();
  });
  tearDownAll(GetIt.I.reset);

  for (final (name, phase) in [
    ('pick', ExportPhase.pick),
    ('preparing', ExportPhase.preparing),
    ('ready', ExportPhase.ready),
  ]) {
    screenGolden(
      'export $name',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1100),
        providers: [
          BlocProvider<ExportCubit>(
            create: (_) => _SeededExport(hub, sheet(phase)),
          ),
        ],
        _sheet('Export 24/7 video', const ExportSheet()),
      ),
      pump: precacheThenPump(4),
    );
  }

  screenGolden(
    'export failed',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      providers: [
        BlocProvider<ExportCubit>(
          create: (_) => _SeededExport(
            hub,
            sheet(
              ExportPhase.failed,
              failure: const AppFailure(
                FailureKind.unknown,
                code: 'disk_full',
                status: 409,
              ),
            ),
          ),
        ),
      ],
      _sheet('Export 24/7 video', const ExportSheet()),
    ),
  );

  screenGolden(
    'sd schedule',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      providers: [
        BlocProvider<SdScheduleCubit>(
          create: (_) => _SeededSd(
            hub,
            SdScheduleState(
              loading: false,
              schedule: card,
              // An edit not saved yet: around the clock all week.
              edits: [card.weekOf('timer')!.withHours('1' * 168)],
            ),
          ),
        ),
      ],
      const SdScheduleView(),
    ),
  );

  screenGolden(
    'sd schedule unsupported',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 600),
      providers: [
        BlocProvider<SdScheduleCubit>(
          create: (_) => _SeededSd(
            hub,
            const SdScheduleState(
              loading: false,
              failure: AppFailure(
                FailureKind.unsupported,
                code: 'unsupported',
                status: 409,
              ),
            ),
          ),
        ),
      ],
      const SdScheduleView(),
    ),
  );

  final yesterday = DateTime(2026, 10, 3);
  final hdRecordings = [
    for (final r in DemoHub.recordings(
      DemoHub.livingId,
      yesterday,
      testNow,
    ).reversed)
      Recording(
        id: '${r.id}-main',
        start: r.start,
        end: r.end,
        sizeBytes: r.sizeBytes * 3,
        stream: StreamKind.main.name,
      ),
  ];
  screenGolden(
    'recordings hd',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1400),
      providers: [
        BlocProvider<RecordingsCubit>(
          create: (_) => _SeededRecordings(
            hub,
            RecordingsState(
              loading: false,
              stream: StreamKind.main,
              days: [for (var d = 4; d >= 1; d--) DateTime(2026, 10, d)],
              day: yesterday,
              recordings: hdRecordings,
              selected: hdRecordings[3],
              source: ClipAsset(DemoHub.clipAsset(DemoHub.livingId, 'person')!),
            ),
          ),
        ),
      ],
      const RecordingsView(cameraName: 'Living Room'),
    ),
    pump: precacheThenPump(6),
  );

  screenGolden(
    'snapshot sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      _sheet(
        'Snapshot',
        SnapshotSheet(
          jpeg: snapshot,
          onSave: () async => SaveOutcome.saved,
          onShare: () async {},
        ),
      ),
    ),
    pump: precacheThenPump(4),
  );

  // A camera that sends no audio: the switch can't be turned on.
  screenGolden(
    'hub recording no audio',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      providers: [
        BlocProvider<HubRecordingCubit>(
          create: (_) => _SeededHubRecording(
            hub,
            const HubRecordingState(
              loading: false,
              recording: LocalRecording(
                plan: LocalRecordingPlan(audio: false),
                streams: [StreamKind.main, StreamKind.sub],
                audio: LocalAudio(),
              ),
            ),
          ),
        ),
      ],
      const HubRecordingView(cameraName: 'Garage'),
    ),
  );

  test('the demo card has a week per trigger', () {
    expect(card.schedule, hasLength(4));
    expect(ready.audio, isTrue);
  });
}
