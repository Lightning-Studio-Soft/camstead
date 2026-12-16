import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/export_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/export_sheet.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A hub whose disk fills while it writes the export.
class _FillsUpHub extends FakeHubRepository {
  _FillsUpHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<VideoExport>> export(String exportId) async {
    final e = (await super.export(exportId)).valueOrNull!;
    return Ok(
      VideoExport(
        id: e.id,
        cameraId: e.cameraId,
        state: ExportState.failed,
        error: 'disk_full',
        from: e.from,
        to: e.to,
      ),
    );
  }
}

/// A hub with no room for the copy at all.
class _FullHub extends FakeHubRepository {
  _FullHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<VideoExport>> createExport(
    String cameraId,
    ExportRequest request,
  ) async => const Err(
    AppFailure(FailureKind.unknown, code: 'disk_full', status: 409),
  );
}

void main() {
  // The Living Room records 24/7 from 03:20 to now (the demo's day).
  final runStart = testNow.subtract(const Duration(hours: 3));
  final run = TimelineContinuous(
    start: runStart,
    end: testNow,
    stream: StreamKind.sub,
    segments: 180,
    recording: true,
  );
  final at = testNow.subtract(const Duration(minutes: 10, seconds: 42));

  ExportCubit cubit(
    FakeHubRepository hub, {
    Sharer? sharer,
    GallerySaver? gallery,
  }) {
    final (from, to) = ExportCubit.initialSpan(at, run.start, run.end);
    return ExportCubit(
      hub,
      cameraId: DemoHub.livingId,
      from: from,
      to: to,
      earliest: run.start,
      latest: run.end,
      sharer: sharer ?? RecordingSharer(),
      gallery: gallery ?? RecordingGallerySaver(),
      pollEvery: Duration.zero,
    );
  }

  group('ExportCubit', () {
    test('opens on five whole minutes from the playhead', () {
      final (from, to) = ExportCubit.initialSpan(at, run.start, run.end);
      expect(from, testNow.subtract(const Duration(minutes: 11)));
      expect(to.difference(from), const Duration(minutes: 5));
      // Near the run's end it stops there.
      final late = ExportCubit.initialSpan(
        testNow.subtract(const Duration(minutes: 1)),
        run.start,
        run.end,
      );
      expect(late.$2, run.end);
    });

    blocTest<ExportCubit, ExportSheetState>(
      'the span stays inside the run, after its start, and an hour at most',
      build: () => cubit(fakeHub()),
      act: (c) {
        // Before the run: its start; the end comes within the hour.
        c.setFrom(runStart.subtract(const Duration(hours: 1)));
        expect(c.state.from, runStart);
        expect(c.state.length, maxExportSpan);
        // Past now: now, and the start follows to an hour before.
        c.setTo(testNow.add(const Duration(hours: 1)));
        expect(c.state.to, testNow);
        expect(c.state.from, testNow.subtract(maxExportSpan));
        // The run's very start: the minute after it.
        c.setTo(runStart);
        expect(
          (c.state.from, c.state.to),
          (runStart, runStart.add(const Duration(minutes: 1))),
        );
        // The run's very end: the minute before it.
        c.setFrom(testNow);
        expect(
          (c.state.from, c.state.to),
          (testNow.subtract(const Duration(minutes: 1)), testNow),
        );
      },
      verify: (c) => expect(c.state.valid, isTrue),
    );

    final hub = fakeHub();
    final sharer = RecordingSharer();
    final gallery = RecordingGallerySaver();
    blocTest<ExportCubit, ExportSheetState>(
      'prepares, polls, downloads, then saves and shares; closing deletes it',
      build: () {
        hub.exportPolls = 2;
        return cubit(hub, sharer: sharer, gallery: gallery);
      },
      act: (c) async {
        await c.start();
        expect(await c.saveToGallery(), SaveOutcome.saved);
        await c.share();
      },
      verify: (c) async {
        expect(c.state.phase, ExportPhase.ready);
        expect(c.state.export!.ready, isTrue);
        expect(c.state.export!.audio, isTrue, reason: 'the plan keeps sound');
        expect(c.state.source, isA<ClipAsset>());
        expect(gallery.saved.single, endsWith('-5min.mp4'));
        expect(sharer.shared.single, gallery.saved.single);
        // The cubit was closed: the hub's copy goes.
        await Future<void>.delayed(Duration.zero);
        expect(hub.deletedExports, [c.state.export!.id]);
      },
    );

    blocTest<ExportCubit, ExportSheetState>(
      'goes through preparing and downloading on its way',
      build: () => cubit(fakeHub()),
      act: (c) => c.start(),
      verify: (c) {},
      expect: () => [
        isA<ExportSheetState>().having(
          (s) => s.phase,
          'phase',
          ExportPhase.preparing,
        ),
        isA<ExportSheetState>().having((s) => s.export, 'export', isNotNull),
        isA<ExportSheetState>().having(
          (s) => s.phase,
          'phase',
          ExportPhase.downloading,
        ),
        // Download progress.
        ...List.filled(
          3,
          isA<ExportSheetState>().having(
            (s) => s.progress,
            'progress',
            greaterThan(0),
          ),
        ),
        isA<ExportSheetState>().having(
          (s) => s.phase,
          'phase',
          ExportPhase.ready,
        ),
      ],
    );

    blocTest<ExportCubit, ExportSheetState>(
      'a disk that fills while joining fails with its code; Retry picks again',
      build: () => cubit(_FillsUpHub()),
      act: (c) async {
        await c.start();
        expect(c.state.phase, ExportPhase.failed);
        expect(c.state.failure!.code, 'disk_full');
        c.again();
      },
      verify: (c) {
        expect(c.state.phase, ExportPhase.pick);
        expect(c.state.failure, isNull);
      },
    );

    blocTest<ExportCubit, ExportSheetState>(
      'a span with no 24/7 video says so',
      build: () {
        final (from, _) = ExportCubit.initialSpan(at, run.start, run.end);
        // The Front Door records events only.
        return ExportCubit(
          fakeHub(),
          cameraId: DemoHub.doorId,
          from: from,
          to: from.add(const Duration(minutes: 3)),
          earliest: run.start,
          latest: run.end,
          sharer: RecordingSharer(),
          pollEvery: Duration.zero,
        );
      },
      act: (c) => c.start(),
      verify: (c) => expect(c.state.failure!.code, 'no_video'),
    );
  });

  group('ExportSheet', () {
    Future<ExportCubit> pump(WidgetTester tester, FakeHubRepository hub) async {
      tester.view.physicalSize = const Size(390, 844) * 3;
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final c = cubit(hub);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: BlocProvider.value(value: c, child: const ExportSheet()),
          ),
        ),
      );
      return c;
    }

    testWidgets('pick, export, then Download and Share', (tester) async {
      final hub = fakeHub()..exportPolls = 0;
      final c = await pump(tester, hub);
      expect(find.byKey(const Key('export.cap')), findsOneWidget);
      expect(find.byKey(const Key('export.download')), findsNothing);
      await tester.tap(find.byKey(const Key('export.start')));
      await tester.runAsync(() => Future<void>.delayed(Duration.zero));
      await tester.pumpAndSettle();
      expect(c.state.phase, ExportPhase.ready);
      expect(find.byKey(const Key('export.ready')), findsOneWidget);
      expect(find.byKey(const Key('export.download')), findsOneWidget);
      expect(find.byKey(const Key('export.share')), findsOneWidget);
    });

    testWidgets('a failure says why and offers Retry', (tester) async {
      final c = await pump(tester, _FullHub());
      await c.start();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('export.failed')), findsOneWidget);
      await tester.tap(find.byKey(const Key('export.again')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('export.start')), findsOneWidget);
    });
  });
}
