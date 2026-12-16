import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';

const _limit = AppFailure(FailureKind.relayLimit, code: 'relay_limit');

/// "Get more" bought relay while live view showed the limit: the hub
/// hears it from the cloud within a minute, so live view tries again a few
/// times, says so meanwhile, and stops after about 90 s.
void main() {
  late FakeLiveEngine engine;

  setUp(() => engine = FakeLiveEngine());

  LiveCubit cubit() => LiveCubit(
    hub: fakeHub(),
    engine: engine,
    sharer: RecordingSharer(),
    clock: testClock,
    cameraId: DemoHub.livingId,
  );

  test('tries again every 15 s until the video plays', () {
    fakeAsync((async) {
      final c = cubit();
      unawaited(c.start());
      async.flushMicrotasks();
      engine.opened.last.fail(_limit);
      async.flushMicrotasks();
      expect(c.state.relayBack, isFalse);

      unawaited(c.retryAfterPurchase());
      async.flushMicrotasks();
      expect(engine.opened, hasLength(2));
      expect(c.state.relayBack, isTrue);

      // The hub hasn't heard yet: still the limit, said as "on its way".
      engine.opened.last.fail(_limit);
      async.flushMicrotasks();
      expect(c.state.phase, LivePhase.failed);
      expect(c.state.relayBack, isTrue);
      async.elapse(const Duration(seconds: 14));
      expect(engine.opened, hasLength(2));
      async.elapse(const Duration(seconds: 2));
      expect(engine.opened, hasLength(3));
      expect(c.state.relayBack, isTrue);

      engine.opened.last.play();
      async.flushMicrotasks();
      expect(c.state.phase, LivePhase.playing);
      expect(c.state.relayBack, isFalse);
      async.elapse(const Duration(minutes: 2));
      expect(engine.opened, hasLength(3), reason: 'no more tries');
      unawaited(c.close());
      async.flushMicrotasks();
    });
  });

  test('gives up after 6 more tries and shows the limit again', () {
    fakeAsync((async) {
      final c = cubit();
      unawaited(c.start());
      async.flushMicrotasks();
      unawaited(c.retryAfterPurchase());
      async.flushMicrotasks();
      for (var i = 0; i < 7; i++) {
        engine.opened.last.fail(_limit);
        async
          ..flushMicrotasks()
          ..elapse(const Duration(seconds: 16));
      }
      // 1 at start, 1 right after buying, 6 timed tries.
      expect(engine.opened, hasLength(8));
      expect(c.state.phase, LivePhase.failed);
      expect(c.state.failure?.kind, FailureKind.relayLimit);
      expect(c.state.relayBack, isFalse);
      unawaited(c.close());
      async.flushMicrotasks();
    });
  });
}
