import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/history/presentation/cubit/history_search_cubit.dart';
import 'package:camstead/features/local_ai/presentation/cubit/local_ai_cubit.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// The hub that answers with a model still downloading, then ready.
class _Downloading extends FakeHubRepository {
  _Downloading() : super(clock: testClock, bundle: DiskBundle());

  int reads = 0;

  @override
  Future<Result<AiStatus>> ai() async {
    reads++;
    final done = reads >= 3;
    return Ok(
      aiStatus.copyWith(
        tasks: [
          for (final t in aiStatus.tasks)
            if (t.task == AiTaskName.detection)
              t.copyWith(
                on: true,
                state: done ? AiModelState.ready : AiModelState.downloading,
                downloaded: done ? t.model!.size : t.model!.size ~/ 2,
              )
            else
              t,
        ],
      ),
    );
  }
}

HubEvent _event(String kind, EventAi? ai) => HubEvent(
  id: 'e1',
  cameraId: 'c1',
  kind: kind,
  startedAt: testNow,
  hasSnapshot: false,
  ai: ai,
);

void main() {
  final l = AppLocalizationsEn();

  group('labels', () {
    test('an event says what the AI saw of its kind, else its kind', () {
      const dogAndMan = EventAi(byHub: true, labels: ['person', 'dog']);
      expect(eventLabel(l, _event(Detection.pet, dogAndMan)), 'Dog');
      expect(eventLabel(l, _event(Detection.person, dogAndMan)), 'Person');
      // Nothing of the event's kind, a word the app doesn't know, no AI.
      expect(eventLabel(l, _event(Detection.vehicle, dogAndMan)), 'Vehicle');
      expect(
        eventLabel(l, _event(Detection.pet, const EventAi(labels: ['yak']))),
        'Pet',
      );
      expect(eventLabel(l, _event(Detection.motion, null)), 'Motion');
    });

    test('an event keeps what the AI found through JSON', () {
      final e = _event(
        Detection.vehicle,
        const EventAi(labels: ['truck'], caption: 'An orange pickup truck'),
      );
      expect(HubEvent.fromJson(e.toJson()), e);
      expect(HubEvent.fromJson(e.toJson()).aiLabel, 'truck');
      expect(e.withoutClip().ai, e.ai);
    });
  });

  group('LocalAiCubit', () {
    test('loads, and only the owner switches a task on', () async {
      final hub = fakeHub();
      final cubit = LocalAiCubit(hub);
      await cubit.load();
      expect(cubit.state.load, LocalAiLoad.ready);
      expect(cubit.state.status!.task(AiTaskName.search)!.on, isFalse);

      await cubit.setTask(AiTaskName.search, on: true);
      final search = cubit.state.status!.task(AiTaskName.search)!;
      expect((search.on, search.ready), (true, true));
      expect(hub.aiWrites, [const AiPatch(search: true)]);
      expect(cubit.state.saving, isEmpty);
      await cubit.close();

      final admin = LocalAiCubit(fakeHub(role: HubRole.admin));
      await admin.load();
      await admin.setTask(AiTaskName.search, on: true);
      // Refused: the switch goes back and a toast says why.
      expect(admin.state.status!.task(AiTaskName.search)!.on, isFalse);
      expect(admin.state.effectId, 1);
      expect(admin.state.failure, isNotNull);
      await admin.close();
    });

    test('asks again while a model downloads, then stops', () {
      fakeAsync((async) {
        final hub = _Downloading();
        final cubit = LocalAiCubit(hub);
        unawaited(cubit.load());
        async.flushMicrotasks();
        expect(cubit.state.status!.downloading, isTrue);
        expect(
          cubit.state.status!.task(AiTaskName.detection)!.progress,
          closeTo(0.5, 0.01),
        );
        async
          ..elapse(const Duration(seconds: 1))
          ..elapse(const Duration(seconds: 1));
        expect(hub.reads, 3);
        expect(cubit.state.status!.downloading, isFalse);
        async.elapse(const Duration(seconds: 5));
        expect(hub.reads, 3);
        unawaited(cubit.close());
        async.flushMicrotasks();
      });
    });
  });

  group('HistorySearchCubit', () {
    test("finds events by the AI's words and clears", () async {
      final hub = fakeHub();
      final cubit = HistorySearchCubit(hub);
      await cubit.search('  ');
      expect(cubit.state.active, isFalse);

      await cubit.search('nothing like this');
      expect(cubit.state.status, HistorySearchStatus.done);
      expect(cubit.state.result!.results, isEmpty);

      // The demo's events are matched by their kind too.
      await cubit.search('person');
      expect(cubit.state.query, 'person');
      expect(cubit.state.result!.by, SearchBy.words);
      expect(cubit.state.result!.results.map((h) => h.event.kind).toSet(), {
        Detection.person,
      });

      cubit.clear();
      expect(cubit.state, const HistorySearchState());
      await cubit.close();
    });
  });
}
