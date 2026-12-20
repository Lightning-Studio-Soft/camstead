import 'dart:async';
import 'dart:typed_data';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:clock/clock.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter/foundation.dart' show debugPrint;
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/camera_settings_fixtures.dart';
import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';

/// A demo hub whose floodlight never answers.
class _LightFails extends FakeHubRepository {
  _LightFails() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<LightState>> setLight(
    String cameraId,
    LightRequest request,
  ) async => const Err(AppFailure(FailureKind.offline));
}

/// A viewer's hub whose camera disappears when [gone] (taken out of scope).
class _Revoked extends FakeHubRepository {
  _Revoked()
    : super(clock: testClock, bundle: DiskBundle(), role: HubRole.viewer);

  bool gone = false;
  int recordingAsked = 0;

  @override
  Future<Result<Camera>> camera(String id) async => gone
      ? const Err(AppFailure(FailureKind.notFound, code: 'not_found'))
      : await super.camera(id);

  @override
  Future<Result<ManualRecording>> recording(String cameraId) {
    recordingAsked++;
    return super.recording(cameraId);
  }
}

/// A hub whose recording starts capturing before its answer arrives (the
/// WebSocket update overtakes the HTTP answer).
class _CapturesBeforeAnswering extends FakeHubRepository {
  _CapturesBeforeAnswering() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<ManualRecording>> startRecording(
    String cameraId,
    String stream,
  ) async {
    final started = await super.startRecording(cameraId, stream);
    capture(started.valueOrNull!.clip!.id);
    await Future<void>.delayed(Duration.zero);
    return started; // still says it isn't capturing
  }
}

/// The demo hub, whose cameras' HD is H.265 (ADR 0049).
class _H265Main extends FakeHubRepository {
  _H265Main() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<Camera>> camera(String id) async {
    final r = await super.camera(id);
    final c = r.valueOrNull;
    if (c == null) return r;
    return Ok(
      Camera.fromJson({
        ...c.toJson(),
        'streams': [
          for (final s in c.streams)
            {...s.toJson(), if (s.id == 'main') 'codec': 'h265'},
        ],
      }),
    );
  }
}

/// The demo hub, whose garage camera answers once [online].
class _Reachable extends FakeHubRepository {
  _Reachable() : super(clock: testClock, bundle: DiskBundle());

  bool online = false;

  @override
  Future<Result<Camera>> camera(String id) async {
    final r = await super.camera(id);
    final c = r.valueOrNull;
    if (c == null || id != DemoHub.garageId) return r;
    return Ok(
      c.copyWith(status: online ? CameraStatus.online : CameraStatus.offline),
    );
  }
}

void main() {
  late FakeHubRepository hub;
  late FakeLiveEngine engine;
  late RecordingSharer sharer;

  setUp(() {
    hub = fakeHub();
    engine = FakeLiveEngine();
    sharer = RecordingSharer();
  });

  LiveCubit cubit([String id = DemoHub.livingId, Clock? clock]) => LiveCubit(
    hub: hub,
    engine: engine,
    sharer: sharer,
    clock: clock ?? testClock,
    cameraId: id,
  );

  blocTest<LiveCubit, LiveState>(
    'emits connecting, then playing when the first frame lands',
    build: cubit,
    act: (c) async {
      await c.start();
      engine.opened.single.play();
    },
    skip: 1,
    verify: (c) {
      expect(c.state.phase, LivePhase.playing);
      expect(c.state.quality, 'sub');
      expect(c.state.view, same(engine.opened.single));
    },
  );

  test('opens the sub stream; playing on the first frame; loads picture and events', () async {
    final c = cubit();
    await c.start();
    await Future<void>.delayed(Duration.zero);
    expect(engine.opened.single.stream, 'sub');
    expect(c.state.phase, LivePhase.connecting);
    expect(c.state.camera?.name, 'Living Room');
    expect(c.state.placeholder, isNotNull);
    expect(c.state.events, isNotEmpty);
    expect(c.state.events.every((e) => e.cameraId == DemoHub.livingId), isTrue);
    engine.opened.single.play();
    expect(c.state.phase, LivePhase.playing);
    await c.close();
    expect(
      engine.opened.single.closed,
      isTrue,
      reason: 'leaving ends the session',
    );
  });

  test(
    'HD swaps without a gap: old stream plays until the new first frame',
    () async {
      final c = cubit();
      await c.start();
      final sd = engine.opened.single..play();
      c.toggleHd();
      final hd = engine.opened.last;
      expect(hd.stream, 'main');
      expect(c.state.switching, isTrue);
      expect(identical(c.state.view, sd), isTrue, reason: 'still showing SD');
      expect(sd.closed, isFalse);
      hd.play();
      expect(identical(c.state.view, hd), isTrue);
      expect(c.state.hd, isTrue);
      expect(c.state.switching, isFalse);
      expect(sd.closed, isTrue);
      await c.close();
    },
  );

  test('a failed HD swap keeps SD playing and says so once', () async {
    final c = cubit();
    await c.start();
    engine.opened.single.play();
    c.toggleHd();
    engine.opened.last.fail(const AppFailure(FailureKind.offline));
    expect(c.state.hd, isFalse);
    expect(c.state.phase, LivePhase.playing);
    expect(c.state.effect, LiveEffect.hdFailed);
    await c.close();
  });

  group('H.265 (ADR 0049)', () {
    test('an H.265 main: HD only where the phone decodes H.265', () async {
      hub = _H265Main();
      engine = FakeLiveEngine(decodable: {'h264'});
      final c = cubit();
      await c.start();
      await pumpEventQueue();
      expect(c.state.camera?.stream('main')?.codec, 'h265');
      expect(c.state.decodes, {'h264'});
      expect(c.state.camera?.hasHd, isTrue);
      expect(c.state.hdPlayable, isFalse);
      engine.opened.single.play();
      c.toggleHd();
      expect(engine.opened, hasLength(1), reason: 'no HD session opened');
      expect(c.state.switching, isFalse);
      await c.close();

      engine = FakeLiveEngine();
      final d = cubit();
      await d.start();
      await pumpEventQueue();
      expect(d.state.hdPlayable, isTrue);
      engine.opened.single.play();
      d.toggleHd();
      expect(engine.opened.last.asked, 'main');
      await d.close();
    });

    test('the hub serves Standard for HD: the view says Standard', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.play();
      c.toggleHd();
      final asked = engine.opened.last..stream = 'sub';
      expect(asked.asked, 'main');
      asked.play();
      expect(identical(c.state.view, asked), isTrue);
      expect(c.state.hd, isFalse, reason: 'Standard, as served');
      await c.close();
    });

    test('a camera this phone can not decode says why', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.fail(
        const AppFailure(
          FailureKind.unknown,
          code: LiveCubit.codecUnsupportedCode,
        ),
      );
      expect(c.state.phase, LivePhase.failed);
      expect(c.state.failure?.code, 'codec_unsupported');
      expect(engine.opened, hasLength(1), reason: 'no retry by itself');
      await c.close();
    });
  });

  test(
    'manual recording survives navigation and saves independently',
    () async {
      final first = cubit();
      await first.start();
      engine.opened.single.play();
      await first.toggleRecording();
      final clip = first.state.recording.clip!;
      expect(clip.kept, isTrue);
      expect(clip.manual, isTrue);
      expect(first.state.recording.active, isTrue);
      hub.capture(clip.id); // the camera's keyframe
      await first.close();
      final reopened = cubit();
      await reopened.start();
      engine.opened.last.play();
      await Future<void>.delayed(Duration.zero);
      expect(reopened.state.recording.clip?.id, clip.id);
      await reopened.toggleRecording();
      expect(reopened.state.recording.active, isFalse);
      expect(reopened.state.effect, LiveEffect.recordingSaved);
      expect((await hub.clip(clip.id)).valueOrNull?.kept, isTrue);
      await reopened.close();
      await hub.dispose();
    },
  );

  group('manual recording says what the hub captures', () {
    test("Starting until the camera's keyframe; the timer counts from it", () {
      fakeAsync((async) {
        var now = testNow;
        final clock = Clock(() => now);
        final h = FakeHubRepository(clock: clock, bundle: DiskBundle());
        final c = LiveCubit(
          hub: h,
          engine: engine,
          sharer: sharer,
          clock: clock,
          cameraId: DemoHub.livingId,
        );
        void wait(Duration d) {
          for (var i = 0; i < d.inMilliseconds ~/ 100; i++) {
            now = now.add(const Duration(milliseconds: 100));
            async.elapse(const Duration(milliseconds: 100));
          }
        }

        unawaited(c.start());
        async.flushMicrotasks();
        engine.opened.single.play();
        unawaited(c.toggleRecording());
        async.flushMicrotasks();
        expect(c.state.recording.active, isTrue);
        expect(c.state.recording.starting, isTrue, reason: 'nothing yet');
        expect(c.state.recording.capturing, isFalse);
        expect(c.state.recordElapsed, 0);
        wait(const Duration(milliseconds: 600));
        expect(c.state.recording.starting, isTrue);
        expect(c.state.recordElapsed, 0, reason: 'no timer before video');
        // The demo camera's keyframe, 0.7 s after the press.
        wait(const Duration(milliseconds: 100));
        expect(c.state.recording.capturing, isTrue);
        expect(
          c.state.recording.clip!.startedAt,
          testNow.add(const Duration(milliseconds: 700)),
          reason: 'the recording starts with its first frame',
        );
        wait(const Duration(seconds: 5));
        expect(c.state.recordElapsed, 5, reason: 'from the first frame');
        unawaited(c.close());
        unawaited(h.dispose());
        async.flushMicrotasks();
      });
    });

    test('Cancel before the keyframe keeps nothing and says nothing', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.play();
      await c.toggleRecording();
      final id = c.state.recording.clip!.id;
      expect(c.state.recording.starting, isTrue);
      LiveEffect? effect;
      final sub = c.stream.listen((s) => effect ??= s.effect);
      await c.toggleRecording();
      expect(c.state.recording.active, isFalse);
      expect(c.state.recordBusy, isFalse);
      expect(effect, isNull, reason: 'a cancel is not a failure');
      expect((await hub.clip(id)).valueOrNull, isNull);
      await sub.cancel();
      await c.close();
      await hub.dispose();
    });

    test('capture announced before the start answer is not missed', () async {
      final h = _CapturesBeforeAnswering();
      final c = LiveCubit(
        hub: h,
        engine: engine,
        sharer: sharer,
        clock: testClock,
        cameraId: DemoHub.livingId,
      );
      await c.start();
      engine.opened.single.play();
      await c.toggleRecording();
      expect(c.state.recording.capturing, isTrue);
      await c.close();
      await h.dispose();
    });

    test(
      'a camera that stops sending shows Waiting; the timer rests',
      () async {
        final c = cubit();
        await c.start();
        engine.opened.single.play();
        await c.toggleRecording();
        final clip = c.state.recording.clip!;
        hub.capture(clip.id);
        await Future<void>.delayed(Duration.zero);
        expect(c.state.recording.capturing, isTrue);
        final paused = c.state.recording.clip!.copyWith(
          capturing: false,
          durationMs: 3000,
        );
        hub.push(ClipChanged(paused));
        await Future<void>.delayed(Duration.zero);
        expect(c.state.recording.waiting, isTrue);
        expect(c.state.recording.starting, isFalse);
        expect(c.state.recordElapsed, 0);
        hub.push(ClipChanged(paused.copyWith(capturing: true)));
        await Future<void>.delayed(Duration.zero);
        expect(c.state.recording.capturing, isTrue, reason: 'video is back');
        await c.close();
        await hub.dispose();
      },
    );

    test('HD stays as it is while recording', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.play();
      c.toggleHd();
      engine.opened.last.play();
      expect(c.state.hd, isTrue);
      await c.toggleRecording();
      expect(c.state.recording.active, isTrue);
      c.toggleHd();
      expect(engine.opened, hasLength(2), reason: 'no Standard session');
      expect(c.state.hd, isTrue);
      expect(c.state.switching, isFalse);
      await c.close();
      await hub.dispose();
    });

    test('Record waits while another stream connects (an HD swap)', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.play();
      c.toggleHd(); // connecting behind Standard
      await c.toggleRecording();
      expect(c.state.recording.active, isFalse, reason: 'which stream?');
      await c.close();
      await hub.dispose();
    });
  });

  test(
    'recording completion and deletion updates clear the controls',
    () async {
      final c = cubit();
      await c.start();
      engine.opened.single.play();
      await c.toggleRecording();
      final clip = c.state.recording.clip!;
      hub.push(ClipChanged(clip.copyWith(recording: false, durationMs: 4000)));
      await Future<void>.delayed(Duration.zero);
      expect(c.state.recording.active, isFalse);
      expect(c.state.effect, LiveEffect.recordingSaved);
      hub.push(ClipRemoved(clip.id));
      await Future<void>.delayed(Duration.zero);
      expect(c.state.recording.clip, isNull);
      await c.close();
      await hub.dispose();
    },
  );

  test(
    'no sound on this computer: video only, in SD and HD, no Sound or Talk',
    () async {
      engine = FakeLiveEngine(sound: false);
      final c = cubit();
      expect(c.sound, isFalse);
      await c.start();
      final sd = engine.opened.single..play();
      expect(sd.audio, isFalse, reason: 'the offer asks for video only');
      c.toggleSound();
      expect(c.state.muted, isTrue);
      await c.startTalk();
      expect(c.state.talking, isFalse);
      c.toggleHd();
      expect(engine.opened.last.stream, 'main');
      expect(engine.opened.last.audio, isFalse);
      await c.close();
    },
  );

  test('with sound, live asks for the camera sound too', () async {
    final c = cubit();
    expect(c.sound, isTrue);
    await c.start();
    expect(engine.opened.single.audio, isTrue);
    await c.close();
  });

  test(
    'talk needs live video, blocks HD swaps, and stops on background',
    () async {
      final c = cubit();
      await c.start();
      await c.startTalk();
      expect(c.state.talking, isFalse);
      engine.opened.single.play();
      await c.startTalk();
      expect(c.state.talking, isTrue);
      c.toggleHd();
      expect(engine.opened, hasLength(1));
      await c.pause();
      expect(c.state.talking, isFalse);
      expect(engine.opened.single.talking, isFalse);
      c.resume();
      expect(engine.opened.last.talking, isFalse);
      await c.close();
    },
  );

  group('answering a doorbell ring (ADR 0023)', () {
    test('talk starts with the first frame', () async {
      final c = cubit(DemoHub.doorId);
      await c.start();
      c.answer();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.talking, isFalse, reason: 'no video yet');
      engine.opened.single.play();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.talking, isTrue);
      expect(engine.opened.single.talking, isTrue);
      await c.close();
    });

    test('a tapped ring: the video, the microphone off, until Talk', () async {
      final c = cubit(DemoHub.doorId)..ring();
      await c.start();
      engine.opened.single.play();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.phase, LivePhase.playing);
      expect(c.state.ringing, isTrue);
      expect(c.state.talking, isFalse);
      expect(engine.opened.single.talking, isFalse);
      c.answer();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.talking, isTrue);
      expect(c.state.ringing, isFalse);
      await c.close();
    });

    test('Dismiss on a ring with no page to leave: the plain view', () async {
      final c = cubit(DemoHub.doorId)..ring();
      await c.start();
      engine.opened.single.play();
      c.dismissRing();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.ringing, isFalse);
      expect(c.state.talking, isFalse);
      expect(engine.opened.single.talking, isFalse);
      await c.close();
    });

    test("the ring's picture shows at once, never over a newer one", () {
      final c = cubit(DemoHub.doorId);
      final ring = Uint8List.fromList([1, 2, 3]);
      c.ringPicture(ring);
      expect(c.state.placeholder, ring);
      c.ringPicture(Uint8List.fromList([4]));
      expect(c.state.placeholder, ring);
      return c.close();
    });

    // QA times a tapped ring by this line: once per page, from its build.
    test('says when the alert picture showed, once', () async {
      final lines = <String>[];
      final saved = debugPrint;
      debugPrint = (m, {wrapWidth}) => lines.add(m ?? '');
      addTearDown(() => debugPrint = saved);
      var now = DateTime.utc(2026, 12, 20, 12);
      final c = cubit(DemoHub.doorId, Clock(() => now));
      now = now.add(const Duration(milliseconds: 320));
      c
        ..ringPicture(Uint8List.fromList([1, 2, 3]))
        ..ringPicture(Uint8List.fromList([4, 5]), again: true);
      expect(
        lines.where((l) => l.startsWith('[live] alert picture')).toList(),
        ['[live] alert picture in 320 ms'],
      );
      await c.close();
    });

    test(
      "a repeat ring's picture takes the place of the one shown, until play",
      () async {
        final c = cubit(DemoHub.doorId);
        // The same size: a new ring's picture often is.
        final first = Uint8List.fromList([1, 1]);
        final second = Uint8List.fromList([2, 2]);
        c
          ..ringPicture(first)
          ..ringPicture(second, again: true);
        expect(c.state.placeholder, second);
        await c.start();
        engine.opened.single.play();
        await Future<void>.delayed(Duration.zero);
        expect(c.state.phase, LivePhase.playing);
        c.ringPicture(first, again: true);
        expect(c.state.placeholder, second, reason: 'the video is there');
        await c.close();
      },
    );

    test('a picture is told apart from another of the same size', () {
      final a = Uint8List.fromList([1, 2, 3]);
      final b = Uint8List.fromList([1, 2, 3]);
      final state = LiveState(cameraId: 'door', placeholder: a, snapshot: a);
      // The same list: equal, and no byte is read to say so.
      expect(state.copyWith(talkBusy: false), state);
      expect(state.copyWith(placeholder: a, snapshot: a), state);
      // Another list, even of the same bytes: another picture.
      expect(state.copyWith(placeholder: b), isNot(state));
      expect(state.copyWith(snapshot: b), isNot(state));
      expect(
        const LiveState(cameraId: 'door'),
        const LiveState(cameraId: 'door'),
      );
    });

    test('a ring after Dismiss brings Talk and Dismiss back', () async {
      final c = cubit(DemoHub.doorId)
        ..ring()
        ..dismissRing();
      expect(c.state.ringing, isFalse);
      c.ring();
      expect(c.state.ringing, isTrue);
      await c.close();
    });

    test('answered while already playing: talk at once', () async {
      final c = cubit(DemoHub.doorId);
      await c.start();
      engine.opened.single.play();
      c.answer();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.talking, isTrue);
      await c.close();
    });

    /// The one-shot effects the screen saw.
    List<(LiveEffect, String?)> effects(LiveCubit c) {
      final seen = <(LiveEffect, String?)>[];
      c.stream.listen((s) {
        if (s.effect case final e?) seen.add((e, s.failure?.code));
      });
      return seen;
    }

    test('a refused microphone plays the video and says so', () async {
      final c = cubit(DemoHub.doorId);
      final seen = effects(c);
      await c.start();
      engine.opened.single.onStartTalk = () async => const Err(
        AppFailure(FailureKind.forbidden, code: 'microphone_denied'),
      );
      c.answer();
      engine.opened.single.play();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.phase, LivePhase.playing);
      expect(c.state.talking, isFalse);
      expect(seen, [(LiveEffect.talkFailed, 'microphone_denied')]);
      await c.close();
    });

    test(
      'a camera without a speaker: the video only, and a line why',
      () async {
        // The demo's Front Door has a speaker; the backyard has none.
        final c = cubit(DemoHub.yardId);
        final seen = effects(c);
        await c.start();
        c.answer();
        engine.opened.single.play();
        await Future<void>.delayed(Duration.zero);
        expect(c.state.phase, LivePhase.playing);
        expect(c.state.talking, isFalse);
        expect(engine.opened.single.talking, isFalse);
        expect(seen.map((e) => e.$1), [LiveEffect.answerNoTalk]);
        await c.close();
      },
    );

    test('a viewer watches; talk is for roles that control', () async {
      hub = FakeHubRepository(
        clock: testClock,
        bundle: DiskBundle(),
        role: HubRole.viewer,
      );
      final c = cubit(DemoHub.doorId);
      final seen = effects(c);
      await c.start();
      c.answer();
      engine.opened.single.play();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.talking, isFalse);
      expect(seen.map((e) => e.$1), [LiveEffect.answerNoTalk]);
      await c.close();
    });
  });

  test(
    'cancelling a pending talk request suppresses its late failure',
    () async {
      final c = cubit();
      await c.start();
      final reply = Completer<Result<void>>();
      engine.opened.single
        ..play()
        ..onStartTalk = () => reply.future;
      final starting = c.startTalk();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.talkBusy, isTrue);
      await c.stopTalk();
      reply.complete(
        const Err(AppFailure(FailureKind.forbidden, code: 'microphone_denied')),
      );
      await starting;
      expect(c.state.talkBusy, isFalse);
      expect(c.state.talking, isFalse);
      expect(c.state.effect, isNot(LiveEffect.talkFailed));
      await c.close();
    },
  );

  test(
    'sound starts muted, persists on resume, and never doubles during HD swap',
    () async {
      final c = cubit();
      await c.start();
      final sd = engine.opened.single..play();
      expect(sd.muted, isTrue);
      c.toggleSound();
      expect(sd.muted, isFalse);
      c.toggleHd();
      final hd = engine.opened.last;
      expect(hd.muted, isTrue, reason: 'pending stream must stay silent');
      hd.play();
      expect(sd.muted, isTrue);
      expect(hd.muted, isFalse);
      await c.pause();
      c.resume();
      expect(engine.opened.last.muted, isFalse);
      await c.close();
    },
  );

  test("nothing kept of the camera and the hub not reached yet: the video's "
      'offer is gathered meanwhile', () {
    fakeAsync((async) {
      final reaching = _Reaching();
      final c = LiveCubit(
        hub: reaching,
        engine: engine,
        sharer: sharer,
        clock: testClock,
        cameraId: DemoHub.livingId,
      );
      unawaited(c.start());
      async.elapse(LiveCubit.cameraWait);
      expect(engine.opened, hasLength(1));
      expect(c.state.camera, isNull);
      reaching.reached.complete();
      async.elapse(const Duration(seconds: 1));
      expect(c.state.camera?.id, DemoHub.livingId);
      expect(engine.opened, hasLength(1), reason: 'not opened twice');
      unawaited(c.close());
      async.flushMicrotasks();
    });
  });

  test('an offline camera fails at once, without opening a session', () async {
    final c = cubit(DemoHub.garageId);
    await c.start();
    expect(c.state.phase, LivePhase.failed);
    expect(c.state.failure?.kind, FailureKind.cameraOffline);
    expect(engine.opened, isEmpty);
    await c.close();
  });

  group('the network back (ADR 0048)', () {
    late _Reachable reach;
    LiveCubit garage() => LiveCubit(
      hub: reach,
      engine: engine,
      sharer: sharer,
      clock: testClock,
      cameraId: DemoHub.garageId,
    );
    setUp(() => reach = _Reachable());

    test('tried again: Connecting, then the video once it answers', () async {
      final c = garage();
      await c.start();
      expect(c.state.phase, LivePhase.failed);
      final camera = c.state.camera!;
      reach.push(
        CameraUpdated(camera.copyWith(status: CameraStatus.connecting)),
      );
      await Future<void>.delayed(Duration.zero);
      expect(c.state.phase, LivePhase.connecting);
      expect(c.state.failure, isNull);
      expect(engine.opened, isEmpty, reason: 'no session until it answers');

      reach
        ..online = true
        ..push(CameraUpdated(camera.copyWith(status: CameraStatus.online)));
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(engine.opened, hasLength(1), reason: 'without Retry');
      engine.opened.single.play();
      expect(c.state.phase, LivePhase.playing);
      await c.close();
    });

    test('still nothing: back to why, with Retry', () async {
      final c = garage();
      await c.start();
      final camera = c.state.camera!;
      reach.push(
        CameraUpdated(camera.copyWith(status: CameraStatus.connecting)),
      );
      await Future<void>.delayed(Duration.zero);
      reach.push(CameraUpdated(camera));
      await Future<void>.delayed(Duration.zero);
      expect(c.state.phase, LivePhase.failed);
      expect(c.state.failure?.kind, FailureKind.cameraOffline);
      expect(engine.opened, isEmpty);
      await c.close();
    });

    test('a video that failed reopens when its camera comes back', () async {
      reach.online = true;
      final c = garage();
      await c.start();
      engine.opened.single.fail(const AppFailure(FailureKind.offline));
      expect(c.state.phase, LivePhase.failed);
      final camera = c.state.camera!;
      reach.push(CameraUpdated(camera.copyWith(status: CameraStatus.offline)));
      await Future<void>.delayed(Duration.zero);
      reach.push(CameraUpdated(camera));
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(engine.opened, hasLength(2));
      await c.close();
    });

    test('live view off for this phone stays off', () async {
      reach.online = true;
      final c = garage();
      await c.start();
      engine.opened.single.fail(
        const AppFailure(FailureKind.relayLimit, code: 'relay_limit'),
      );
      final camera = c.state.camera!;
      reach.push(CameraUpdated(camera.copyWith(status: CameraStatus.offline)));
      await Future<void>.delayed(Duration.zero);
      reach.push(CameraUpdated(camera));
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(engine.opened, hasLength(1), reason: 'the relay limit waits');
      await c.close();
    });
  });

  // A ring opened the app away from home: the video's request left for the
  // home network before the helper's session was up, timed out, and the
  // link came back through the helper a moment later (2026-12-17 QA).
  group('the hub back after a video failed out of reach', () {
    test('opens the video again, without Retry', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.fail(const AppFailure(FailureKind.offline));
      expect(c.state.phase, LivePhase.failed);
      hub
        ..push(const LinkChanged(HubLink.offline))
        ..push(const LinkChanged(HubLink.online));
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(engine.opened, hasLength(2), reason: 'without Retry');
      expect(c.state.phase, LivePhase.connecting);
      engine.opened.last.play();
      expect(c.state.phase, LivePhase.playing);
      await c.close();
    });

    test('once, however many times the link says so', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.fail(const AppFailure(FailureKind.offline));
      hub
        ..push(const LinkChanged(HubLink.online))
        ..push(const Resynced())
        ..push(const LinkChanged(HubLink.online));
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(engine.opened, hasLength(2));
      await c.close();
    });

    test('a video playing, or one refused, is left alone', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.play();
      hub.push(const LinkChanged(HubLink.online));
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(engine.opened, hasLength(1), reason: 'playing');

      await c.retry();
      engine.opened.last.fail(
        const AppFailure(FailureKind.relayLimit, code: 'relay_limit'),
      );
      hub.push(const LinkChanged(HubLink.online));
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(engine.opened, hasLength(2), reason: 'the relay limit waits');
      await c.close();
    });
  });

  test(
    'PTZ: move on press, again every second while held, stop on release',
    () {
      fakeAsync((async) {
        final c = cubit();
        unawaited(c.start());
        async.flushMicrotasks();
        c.ptzPress(PtzDirection.left);
        async.elapse(const Duration(milliseconds: 2500));
        c.ptzPress(PtzDirection.leftUp);
        async.elapse(const Duration(milliseconds: 1100));
        c.ptzRelease();
        async.elapse(const Duration(seconds: 5));
        final sent = hub.commands.map((x) => x.$2).toList();
        expect(sent, const [
          PtzRequest.move(PtzDirection.left, speed: 32),
          PtzRequest.move(PtzDirection.left, speed: 32),
          PtzRequest.move(PtzDirection.left, speed: 32),
          PtzRequest.move(PtzDirection.leftUp, speed: 32),
          PtzRequest.move(PtzDirection.leftUp, speed: 32),
          PtzRequest.stop(),
        ]);
        expect(c.state.ptz, isNull);
        unawaited(c.close());
        async.flushMicrotasks();
      });
    },
  );

  test('closing while the joystick is held still stops the camera', () async {
    final c = cubit();
    await c.start();
    c.ptzPress(PtzDirection.right);
    await c.close();
    expect(hub.commands.last.$2, const PtzRequest.stop());
  });

  test('snapshot shares an HD still', () async {
    final c = cubit();
    await c.start();
    await c.shareSnapshot();
    expect(sharer.shared.single, startsWith('camstead-living-room-'));
    await c.close();
  });

  test('siren on (after the hold) and off; each says so once', () async {
    final c = cubit();
    await c.start();
    await c.siren();
    expect(c.state.effect, LiveEffect.sirenOn);
    expect(hub.commands.last.$2, const SirenRequest.on());
    await c.sirenOff();
    expect(c.state.effect, LiveEffect.sirenOff);
    expect(hub.commands.last.$2, const SirenRequest.off());
    await c.close();
  });

  test(
    'going to the background ends the session; coming back reopens it',
    () async {
      final c = cubit();
      await c.start();
      final first = engine.opened.single..play();
      await c.pause();
      expect(first.closed, isTrue);
      c.resume();
      expect(engine.opened, hasLength(2));
      await c.close();
    },
  );

  // QA times a tapped ring by this line. A ring tapped while its camera's
  // page is still open in the background opens no new page: the page comes
  // back and opens the video again, and said nothing (2026-12-17).
  test('a video opened again after the background says its first frame '
      'too', () async {
    final lines = <String>[];
    final saved = debugPrint;
    debugPrint = (m, {wrapWidth}) => lines.add(m ?? '');
    addTearDown(() => debugPrint = saved);
    List<String> frames() =>
        lines.where((l) => l.startsWith('[live] first frame in')).toList();
    final c = cubit();
    await c.start();
    engine.opened.single.play();
    expect(frames(), hasLength(1));
    await c.pause();
    c.resume();
    engine.opened.last.play();
    expect(frames(), hasLength(2), reason: 'back from the background');
    await c.close();
  });

  test(
    "new events for this camera join the strip; an event's end updates it",
    () async {
      final c = cubit();
      await c.start();
      final e = HubEvent(
        id: 'live1',
        cameraId: DemoHub.livingId,
        kind: 'pet',
        startedAt: testNow,
        hasSnapshot: true,
      );
      hub
        ..push(EventArrived(e))
        ..push(
          EventArrived(
            HubEvent(
              id: 'live1',
              cameraId: DemoHub.livingId,
              kind: 'pet',
              startedAt: testNow,
              endedAt: testNow.add(const Duration(seconds: 9)),
              hasSnapshot: true,
            ),
          ),
        );
      await Future<void>.delayed(Duration.zero);
      expect(c.state.events.first.id, 'live1');
      expect(c.state.events.where((x) => x.id == 'live1'), hasLength(1));
      expect(c.state.events.first.ongoing, isFalse);
      await c.close();
    },
  );

  group('floodlight', () {
    test(
      'reads it; the switch moves at once and keeps what the hub says',
      () async {
        final c = cubit(DemoHub.yardId);
        await c.start();
        await pumpEventQueue();
        expect(c.state.light, const LightState(on: false, brightness: 80));
        final switching = c.setLight(on: true);
        expect((c.state.light?.on, c.state.lightBusy), (true, true));
        await switching;
        expect(c.state.light, const LightState(on: true, brightness: 80));
        expect(c.state.lightBusy, isFalse);
        expect(hub.commands.last.$2, const LightRequest(on: true));
        await c.close();
      },
    );

    test('a camera without one is never asked', () async {
      final c = cubit();
      await c.start();
      await pumpEventQueue();
      expect(c.state.light, isNull);
      expect(hub.commands.map((x) => x.$2).whereType<LightRequest>(), isEmpty);
      await c.close();
    });

    test('a failure says so once and shows what the camera reports', () async {
      hub = _LightFails();
      final c = cubit(DemoHub.yardId);
      await c.start();
      await pumpEventQueue();
      final effects = <LiveEffect>[];
      final sub = c.stream.listen((s) {
        if (s.effect case final e?) effects.add(e);
      });
      await c.setLight(on: true);
      await pumpEventQueue();
      await sub.cancel();
      expect(effects, [LiveEffect.lightFailed]);
      expect(c.state.light?.on, isFalse);
      expect(c.state.failure?.kind, FailureKind.offline);
      await c.close();
    });
  });

  group('privacy mode', () {
    test('on ends the video and talk; off reconnects', () async {
      final c = cubit();
      await c.start();
      final first = engine.opened.single..play();
      await c.startTalk();
      expect(c.state.talking, isTrue);
      await c.setPrivacy(on: true);
      await Future<void>.delayed(Duration.zero);
      expect(hub.commands.last.$2, const PrivacyRequest(on: true));
      expect(c.state.private, isTrue);
      expect(c.state.phase, LivePhase.closed);
      expect(c.state.view, isNull);
      expect(c.state.talking, isFalse);
      expect(first.closed, isTrue);
      await c.pause();
      c.resume();
      expect(
        engine.opened,
        hasLength(1),
        reason: 'a sleeping camera stays closed',
      );
      await c.setPrivacy(on: false);
      expect(c.state.private, isFalse);
      expect(engine.opened, hasLength(2));
      expect(c.state.phase, LivePhase.connecting);
      await c.close();
    });

    test('switched in another app: the view follows the hub', () async {
      final c = cubit();
      await c.start();
      final first = engine.opened.single..play();
      final camera = c.state.camera!;
      hub.push(CameraUpdated(camera.copyWith(status: CameraStatus.privacy)));
      await Future<void>.delayed(Duration.zero);
      expect(first.closed, isTrue);
      expect(c.state.phase, LivePhase.closed);
      hub.push(CameraUpdated(camera));
      await Future<void>.delayed(Duration.zero);
      expect(engine.opened, hasLength(2));
      expect(c.state.phase, LivePhase.connecting);
      await c.close();
    });

    test('waking: a failed first attempt is retried once', () async {
      final c = cubit();
      await c.start();
      engine.opened.single.play();
      await c.setPrivacy(on: true);
      await c.setPrivacy(on: false);
      expect(engine.opened, hasLength(2));
      engine.opened.last.fail(const AppFailure(FailureKind.offline));
      await pumpEventQueue();
      expect(engine.opened, hasLength(3), reason: 'the camera is still waking');
      expect(c.state.phase, LivePhase.connecting);
      engine.opened.last.fail(const AppFailure(FailureKind.offline));
      await pumpEventQueue();
      expect(engine.opened, hasLength(3));
      expect(c.state.phase, LivePhase.failed);
      await c.close();
    });

    test('a sleeping camera opens no session and loads no picture', () async {
      final camera = (await hub.camera(DemoHub.livingId)).valueOrNull!;
      hub.push(CameraUpdated(camera.copyWith(status: CameraStatus.privacy)));
      final c = cubit();
      await c.start();
      await Future<void>.delayed(Duration.zero);
      expect(engine.opened, isEmpty);
      expect(c.state.phase, LivePhase.closed);
      expect(c.state.placeholder, isNull);
      await c.close();
    });

    test('a refused switch says so once', () async {
      final c = cubit(DemoHub.doorId);
      await c.start();
      final effects = <LiveEffect>[];
      final sub = c.stream.listen((s) {
        if (s.effect case final e?) effects.add(e);
      });
      await c.setPrivacy(on: true);
      // The stream delivers asynchronously: let it catch up.
      await pumpEventQueue();
      await sub.cancel();
      expect(effects, [LiveEffect.privacyFailed]);
      expect(c.state.failure?.kind, FailureKind.unsupported);
      expect(c.state.private, isFalse);
      expect(c.state.privacyBusy, isFalse);
      await c.close();
    });
  });

  test(
    'a camera taken out of scope stops at once; viewers only watch',
    () async {
      final h = _Revoked();
      final c = LiveCubit(
        hub: h,
        engine: engine,
        sharer: sharer,
        clock: testClock,
        cameraId: DemoHub.livingId,
      );
      await c.start();
      engine.opened.single.play();
      expect(c.state.phase, LivePhase.playing);
      expect(c.controls, isFalse);
      expect(h.recordingAsked, 0, reason: 'the hub answers 403 to viewers');
      h
        ..gone = true
        ..push(const GroupsChanged([]));
      await pumpEventQueue();
      expect(c.state.phase, LivePhase.failed);
      expect(c.state.failure?.kind, FailureKind.notFound);
      expect(engine.opened.single.closed, isTrue);
      await c.close();
    },
  );

  test('at 80 % over the relay it warns once; not over P2P', () async {
    LiveCubit.resetRelayWarnings();
    final h = FakeHubRepository(
      clock: testClock,
      bundle: DiskBundle(),
      relay: const RelayStatus(
        state: RelayState.warning,
        usedBytes: 820000000,
        limitBytes: 1000000000,
      ),
    );

    /// How many times one cubit warned, with its video [relayed] or not.
    Future<int> warnings({required bool relayed}) async {
      final c = LiveCubit(
        hub: h,
        engine: engine,
        sharer: sharer,
        clock: testClock,
        cameraId: DemoHub.livingId,
      );
      var n = 0;
      final sub = c.stream.listen((s) {
        if (s.effect == LiveEffect.relayWarning) n++;
      });
      await c.start();
      engine.opened.last
        ..isRelayed = relayed
        ..play();
      await pumpEventQueue();
      await sub.cancel();
      await c.close();
      return n;
    }

    expect(await warnings(relayed: false), 0, reason: 'P2P costs nothing');
    expect(await warnings(relayed: true), 1);
    expect(await warnings(relayed: true), 0, reason: 'once per run');
  });

  test(
    'HD over a metered relay says so once; not over P2P or own TURN',
    () async {
      LiveCubit.resetRelayWarnings();
      FakeHubRepository hub(RelayStatus relay) => FakeHubRepository(
        clock: testClock,
        bundle: DiskBundle(),
        relay: relay,
      );
      final metered = hub(
        const RelayStatus(
          state: RelayState.ok,
          usedBytes: 120000000,
          limitBytes: 1000000000,
        ),
      );
      // A hub with its own TURN: the relay isn't Camstead's, nothing to count.
      final own = hub(const RelayStatus(state: RelayState.unavailable));

      /// How many notes one cubit gave after switching to HD.
      Future<int> notes(FakeHubRepository h, {required bool relayed}) async {
        final c = LiveCubit(
          hub: h,
          engine: engine,
          sharer: sharer,
          clock: testClock,
          cameraId: DemoHub.livingId,
        );
        var n = 0;
        final sub = c.stream.listen((s) {
          if (s.effect == LiveEffect.relayHd) n++;
        });
        await c.start();
        engine.opened.last
          ..isRelayed = relayed
          ..play();
        await pumpEventQueue();
        expect(n, 0, reason: 'standard says nothing');
        c.toggleHd();
        engine.opened.last
          ..isRelayed = relayed
          ..play();
        await pumpEventQueue();
        await sub.cancel();
        await c.close();
        return n;
      }

      expect(await notes(metered, relayed: false), 0, reason: 'P2P is free');
      expect(await notes(own, relayed: true), 0, reason: 'own TURN');
      expect(await notes(metered, relayed: true), 1);
      expect(await notes(metered, relayed: true), 0, reason: 'once per run');
    },
  );

  group('PTZ over a slow hub', () {
    test('a stop waits for the move it ends; the newest command wins', () {
      fakeAsync((async) {
        final slow = _SlowPtz();
        final c = LiveCubit(
          hub: slow,
          engine: engine,
          sharer: sharer,
          clock: testClock,
          cameraId: DemoHub.livingId,
        );
        unawaited(c.start());
        async.flushMicrotasks();
        c.ptzPress(PtzDirection.left); // in flight for 3 s
        async.elapse(const Duration(milliseconds: 100));
        c.ptzPress(PtzDirection.right); // queued...
        async.elapse(const Duration(milliseconds: 100));
        c.ptzRelease(); // ...and replaced by the stop
        expect(slow.started, [
          const PtzRequest.move(PtzDirection.left, speed: 32),
        ]);
        async.elapse(const Duration(seconds: 7));
        expect(slow.started, const [
          PtzRequest.move(PtzDirection.left, speed: 32),
          PtzRequest.stop(),
        ], reason: 'one at a time, in order');
        unawaited(c.close());
        async.flushMicrotasks();
      });
    });

    test("a request that never answers doesn't hold up the stop", () {
      fakeAsync((async) {
        final slow = _SlowPtz(delay: const Duration(minutes: 5));
        final c = LiveCubit(
          hub: slow,
          engine: engine,
          sharer: sharer,
          clock: testClock,
          cameraId: DemoHub.livingId,
        );
        unawaited(c.start());
        async.flushMicrotasks();
        c.ptzPress(PtzDirection.left); // hangs
        async.elapse(const Duration(milliseconds: 500));
        c.ptzRelease();
        async.elapse(const Duration(seconds: 3));
        expect(
          slow.started.last,
          const PtzRequest.stop(),
          reason: 'sent once the move timed out (3 s)',
        );
        unawaited(c.close());
        async.elapse(const Duration(minutes: 30));
      });
    });

    test('a failed stop is sent again', () async {
      final slow = _SlowPtz(delay: Duration.zero, failStops: 1);
      final c = LiveCubit(
        hub: slow,
        engine: engine,
        sharer: sharer,
        clock: testClock,
        cameraId: DemoHub.livingId,
      );
      await c.start();
      c
        ..ptzPress(PtzDirection.left)
        ..ptzRelease();
      await pumpEventQueue();
      expect(slow.started.where((r) => r.action == 'stop'), hasLength(2));
      await c.close();
    });
  });

  group('frozen video', () {
    LiveCubit watched() => LiveCubit(
      hub: hub,
      engine: engine,
      sharer: sharer,
      clock: testClock,
      cameraId: DemoHub.livingId,
      stallCheck: const Duration(seconds: 1),
      stallAfter: const Duration(seconds: 3),
    );

    test(
      'a video with no new frame for 3 s is replaced by a fresh session',
      () {
        fakeAsync((async) {
          final c = watched();
          unawaited(c.start());
          async.flushMicrotasks();
          final frozen = engine.opened.single
            ..liveStats = const LiveStats(framesDecoded: 50)
            ..play();
          async.elapse(const Duration(milliseconds: 3500));
          expect(engine.opened, hasLength(1), reason: 'not yet: 2.5 s still');
          async.elapse(const Duration(seconds: 1));
          expect(engine.opened, hasLength(2));
          expect(c.state.stalled, isTrue);
          expect(c.state.view, same(frozen), reason: 'the last picture stays');
          final fresh = engine.opened.last;
          expect(fresh.stream, 'sub');
          fresh
            ..liveStats = const LiveStats(framesDecoded: 1)
            ..play();
          expect(c.state.view, same(fresh));
          expect(c.state.stalled, isFalse);
          expect(c.state.phase, LivePhase.playing);
          expect(frozen.closed, isTrue);
          unawaited(c.close());
          async.flushMicrotasks();
        });
      },
    );

    test('a frozen HD video comes back in Standard, and says so', () {
      fakeAsync((async) {
        final c = watched();
        unawaited(c.start());
        async.flushMicrotasks();
        engine.opened.single.play();
        c.toggleHd();
        final hd = engine.opened.last
          ..liveStats = const LiveStats(framesDecoded: 80)
          ..play();
        expect(c.state.hd, isTrue);
        async.elapse(const Duration(milliseconds: 4500));
        final fresh = engine.opened.last;
        expect(fresh.stream, 'sub', reason: 'less for the camera to send');
        LiveEffect? effect;
        final sub = c.stream.listen((s) => effect ??= s.effect);
        fresh.play();
        async.flushMicrotasks();
        expect(c.state.hd, isFalse);
        expect(c.state.view, same(fresh));
        expect(
          effect,
          LiveEffect.hdFailed,
          reason: '"HD isn\'t available now"',
        );
        expect(hd.closed, isTrue);
        unawaited(sub.cancel());
        unawaited(c.close());
        async.flushMicrotasks();
      });
    });

    test('frames coming back first cancel the fresh session', () {
      fakeAsync((async) {
        final c = watched();
        unawaited(c.start());
        async.flushMicrotasks();
        final video = engine.opened.single
          ..liveStats = const LiveStats(framesDecoded: 50)
          ..play();
        async.elapse(const Duration(milliseconds: 4500));
        expect(c.state.stalled, isTrue);
        final fresh = engine.opened.last;
        video.liveStats = const LiveStats(framesDecoded: 60);
        async.elapse(const Duration(seconds: 1));
        expect(c.state.stalled, isFalse);
        expect(fresh.closed, isTrue);
        expect(c.state.view, same(video));
        unawaited(c.close());
        async.flushMicrotasks();
      });
    });

    test(
      'a second fresh session gets a try, then it says why (with Retry)',
      () {
        fakeAsync((async) {
          final c = watched();
          unawaited(c.start());
          async.flushMicrotasks();
          final frozen = engine.opened.single
            ..liveStats = const LiveStats(framesDecoded: 50)
            ..play();
          async.elapse(const Duration(milliseconds: 4500));
          engine.opened.last.fail(const AppFailure(FailureKind.cameraOffline));
          expect(engine.opened, hasLength(3), reason: 'one more try');
          expect(c.state.stalled, isTrue);
          expect(
            c.state.phase,
            LivePhase.playing,
            reason: 'the last picture stays',
          );
          engine.opened.last.fail(const AppFailure(FailureKind.cameraOffline));
          expect(engine.opened, hasLength(3));
          expect(c.state.phase, LivePhase.failed);
          expect(c.state.failure?.kind, FailureKind.cameraOffline);
          expect(c.state.stalled, isFalse);
          expect(frozen.closed, isTrue);
          unawaited(c.close());
          async.flushMicrotasks();
        });
      },
    );

    test('no stats (demo, tests): never called frozen', () {
      fakeAsync((async) {
        final c = watched();
        unawaited(c.start());
        async.flushMicrotasks();
        engine.opened.single.play();
        async.elapse(const Duration(seconds: 20));
        expect(engine.opened, hasLength(1));
        expect(c.state.stalled, isFalse);
        unawaited(c.close());
        async.flushMicrotasks();
      });
    });
  });

  // The codec error's "Switch" (finding 10): the same switch as Camera
  // settings, offered where the video failed for it.
  group('switching a camera this phone can not decode', () {
    const codecFailure = AppFailure(
      FailureKind.unknown,
      code: LiveCubit.codecUnsupportedCode,
    );

    LiveCubit open(CodecHub h) => LiveCubit(
      hub: h,
      engine: engine,
      sharer: sharer,
      clock: testClock,
      cameraId: h265Camera.id,
    );

    test('the owner switches to H.264 and the video opens again', () async {
      final h = CodecHub();
      final c = open(h);
      await c.start();
      engine.opened.single.fail(codecFailure);
      expect(c.canSwitchCodec, isTrue);
      final failure = await c.switchToH264();
      expect(failure, isNull);
      expect(h.codecWrites, [('cam-h265', 'h264')]);
      expect(c.state.codecBusy, isFalse);
      expect(c.canSwitchCodec, isFalse, reason: 'the camera sends H.264 now');
      expect(engine.opened, hasLength(2), reason: 'opened again');
      await c.close();
    });

    test('a switch that fails leaves the panel and says why', () async {
      final h = CodecHub()
        ..codecFailure = const AppFailure(
          FailureKind.cameraOffline,
          code: 'camera_offline',
          status: 409,
        );
      final c = open(h);
      await c.start();
      engine.opened.single.fail(codecFailure);
      final failure = await c.switchToH264();
      expect(failure?.kind, FailureKind.cameraOffline);
      expect(c.state.codecBusy, isFalse);
      expect(c.canSwitchCodec, isTrue, reason: 'still H.265: try again');
      expect(engine.opened, hasLength(1), reason: 'not opened again');
      await c.close();
    });

    test('only the owner is offered it', () async {
      final h = CodecHub(role: HubRole.admin);
      final c = open(h);
      await c.start();
      engine.opened.single.fail(codecFailure);
      expect(c.canSwitchCodec, isFalse);
      expect(await c.switchToH264(), isNull);
      expect(h.codecWrites, isEmpty);
      await c.close();
    });
  });
}

/// A hub that is still being reached: its cameras answer once [reached].
class _Reaching extends FakeHubRepository {
  _Reaching() : super(clock: testClock, bundle: DiskBundle());

  final reached = Completer<void>();

  @override
  Future<Result<Camera>> camera(String id) async {
    await reached.future;
    return await super.camera(id);
  }
}

/// A hub whose PTZ calls take [delay]; the first [failStops] stops fail.
class _SlowPtz extends FakeHubRepository {
  _SlowPtz({this.delay = const Duration(seconds: 3), this.failStops = 0})
    : super(clock: testClock, bundle: DiskBundle());

  final Duration delay;
  int failStops;
  final started = <PtzRequest>[];

  @override
  Future<Result<void>> ptz(String cameraId, PtzRequest request) async {
    started.add(request);
    await Future<void>.delayed(delay);
    if (request.action == 'stop' && failStops > 0) {
      failStops--;
      return const Err(AppFailure(FailureKind.offline));
    }
    return const Ok(null);
  }
}
