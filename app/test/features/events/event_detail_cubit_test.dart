import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:clock/clock.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

void main() {
  late FakeHubRepository hub;
  setUp(() => hub = fakeHub());

  group('EventDetailCubit', () {
    final withPicture = DemoHub.events(testNow)
        .firstWhere((e) => e.hasSnapshot);

    EventDetailCubit detail(HubRepository h, HubEvent e) =>
        EventDetailCubit(hub: h, thumbs: EventThumbs(), event: e);

    blocTest<EventDetailCubit, EventDetailState>(
      'loads the picture and the camera',
      build: () => detail(hub, withPicture),
      act: (c) => c.start(),
      verify: (c) {
        expect(c.state.loading, isFalse);
        expect(c.state.picture, isNotNull);
        expect(c.state.camera?.id, withPicture.cameraId);
      },
    );

    blocTest<EventDetailCubit, EventDetailState>(
      'the owner deletes it',
      build: () => detail(hub, withPicture),
      act: (c) async {
        await c.start();
        await c.delete();
      },
      verify: (c) async {
        expect(c.state.deleted, isTrue);
        final page = await hub.events(limit: 200);
        expect(
          page.valueOrNull!.events.any((e) => e.id == withPicture.id),
          isFalse,
        );
      },
    );

    blocTest<EventDetailCubit, EventDetailState>(
      'plays the clip of an event that has one',
      build: () =>
          detail(hub, DemoHub.events(testNow).firstWhere((e) => e.hasClip)),
      act: (c) => c.playClip(),
      verify: (c) {
        expect(c.state.clipStatus, ClipStatus.ready);
        expect(c.state.clip, isA<ClipAsset>());
      },
    );

    blocTest<EventDetailCubit, EventDetailState>(
      "loads the clip's keep state and keeps it forever",
      build: () =>
          detail(hub, DemoHub.events(testNow).firstWhere((e) => e.hasClip)),
      act: (c) async {
        await c.start();
        expect(c.state.clipInfo?.kept, isFalse);
        await c.setKept(kept: true);
      },
      verify: (c) {
        expect(c.state.clipInfo?.kept, isTrue);
        expect(c.state.clipInfo?.expiresAt, isNull);
        expect(c.state.keeping, isFalse);
      },
    );

    group("back from History's player (Open clip)", () {
      final withClip = DemoHub.events(testNow).firstWhere((e) => e.hasClip);

      blocTest<EventDetailCubit, EventDetailState>(
        'a rename shows; the clip playing here stays',
        build: () => detail(hub, withClip),
        act: (c) async {
          await c.start();
          await c.playClip();
          await hub.updateClip(
            withClip.clipId!,
            const ClipPatch(title: 'Mail'),
          );
          await c.refreshClip();
        },
        verify: (c) {
          expect(c.state.clipInfo?.title, 'Mail');
          expect(c.state.clipStatus, ClipStatus.ready);
          expect(c.state.clip, isA<ClipAsset>());
        },
      );

      blocTest<EventDetailCubit, EventDetailState>(
        'a deleted clip goes from the screen',
        build: () => detail(hub, withClip),
        act: (c) async {
          await c.start();
          await c.playClip();
          await hub.deleteClip(withClip.clipId!);
          await c.refreshClip();
        },
        verify: (c) {
          expect(c.state.clipInfo, isNull);
          expect(c.state.clip, isNull);
          expect(c.state.clipStatus, ClipStatus.idle);
          expect(c.state.camera?.id, withClip.cameraId);
        },
      );
    });

    blocTest<EventDetailCubit, EventDetailState>(
      'no clip, no request',
      build: () =>
          detail(hub, DemoHub.events(testNow).firstWhere((e) => !e.hasClip)),
      act: (c) => c.playClip(),
      expect: () => <EventDetailState>[],
    );

    blocTest<EventDetailCubit, EventDetailState>(
      'a member cannot delete',
      build: () => detail(fakeHub(role: HubRole.member), withPicture),
      act: (c) => c.delete(),
      verify: (c) {
        expect(c.state.deleted, isFalse);
        expect(c.state.failure?.kind, FailureKind.forbidden);
      },
    );

    group("an alert's copy, from when the event started", () {
      final done = DemoHub.events(testNow)
          .firstWhere((e) => e.hasClip && e.hasSnapshot && !e.ongoing);
      // What the push carried: no end, no clip, no picture yet.
      final alertCopy = HubEvent(
        id: done.id,
        cameraId: done.cameraId,
        kind: done.kind,
        startedAt: done.startedAt,
        hasSnapshot: false,
      );

      blocTest<EventDetailCubit, EventDetailState>(
        'becomes the event as it is now: its end, picture and clip',
        build: () => detail(hub, alertCopy),
        act: (c) async {
          expect(c.state.event.ongoing, isTrue);
          expect(c.state.loading, isFalse);
          await c.start();
        },
        verify: (c) {
          expect(c.state.event, done);
          expect(c.state.event.duration, isNotNull);
          expect(c.state.event.hasClip, isTrue);
          expect(c.state.picture, isNotNull);
          expect(c.state.loading, isFalse);
          expect(c.state.clipInfo?.id, done.clipId);
          expect(c.state.failure, isNull);
        },
      );

      // The owner, 2026-12-15: opened from its alert, the page still said
      // "Now", with no picture and no video, six minutes later.
      blocTest<EventDetailCubit, EventDetailState>(
        'left open, it gets its picture, its clip and its end as they come',
        build: () => detail(hub..push(EventArrived(alertCopy)), alertCopy),
        act: (c) async {
          await c.start();
          expect(c.state.event, alertCopy);
          expect(c.state.picture, isNull);
          hub.push(
            EventArrived(
              HubEvent(
                id: done.id,
                cameraId: done.cameraId,
                kind: done.kind,
                startedAt: done.startedAt,
                hasSnapshot: true,
                hasClip: true,
                clipId: done.clipId,
              ),
            ),
          );
          await pumpEventQueue();
          expect(c.state.event.ongoing, isTrue);
          expect(c.state.event.hasClip, isTrue);
          expect(c.state.picture, isNotNull);
          expect(c.state.clipInfo?.id, done.clipId);
          hub.push(EventArrived(done));
          await pumpEventQueue();
        },
        verify: (c) {
          expect(c.state.event, done);
          expect(c.state.loading, isFalse);
          expect(c.state.failure, isNull);
        },
      );

      blocTest<EventDetailCubit, EventDetailState>(
        'opened with the hub away, it catches up when the hub answers',
        build: () => detail(hub = _AwayHub(), alertCopy),
        act: (c) async {
          await c.start();
          expect(c.state.event, alertCopy);
          (hub as _AwayHub).away = false;
          hub.push(const LinkChanged(HubLink.online));
          await pumpEventQueue();
        },
        verify: (c) {
          expect(c.state.event, done);
          expect(c.state.picture, isNotNull);
          expect(c.state.clipInfo?.id, done.clipId);
        },
      );

      blocTest<EventDetailCubit, EventDetailState>(
        'an answer from before its end does not reopen it',
        build: () => detail(hub, done),
        act: (c) async {
          await c.start();
          hub.push(EventArrived(alertCopy));
          await pumpEventQueue();
        },
        verify: (c) => expect(c.state.event, done),
      );

      blocTest<EventDetailCubit, EventDetailState>(
        "another event's news changes nothing",
        build: () => detail(hub, done),
        act: (c) async {
          await c.start();
          final before = c.state;
          hub.push(
            EventArrived(
              DemoHub.events(testNow).firstWhere((e) => e.id != done.id),
            ),
          );
          await pumpEventQueue();
          expect(c.state, before);
        },
      );

      blocTest<EventDetailCubit, EventDetailState>(
        "an older hub's 405 keeps the copy, with no error",
        build: () => detail(_OlderHub(), alertCopy),
        act: (c) => c.start(),
        verify: (c) {
          expect(c.state.event, alertCopy);
          expect(c.state.picture, isNull);
          expect(c.state.clipInfo, isNull);
          expect(c.state.failure, isNull);
          expect(c.state.camera?.id, done.cameraId);
        },
      );

      blocTest<EventDetailCubit, EventDetailState>(
        'an event the hub no longer has keeps the copy',
        build: () => detail(
          hub,
          HubEvent(
            id: 'gone',
            cameraId: done.cameraId,
            kind: done.kind,
            startedAt: done.startedAt,
            hasSnapshot: false,
          ),
        ),
        act: (c) => c.start(),
        verify: (c) {
          expect(c.state.event.id, 'gone');
          expect(c.state.event.ongoing, isTrue);
          expect(c.state.failure, isNull);
        },
      );
    });

    group('opened from its alert', () {
      final done = DemoHub.events(testNow)
          .firstWhere((e) => e.hasClip && e.hasSnapshot && !e.ongoing);
      // What the push carried: no picture yet in the event itself.
      final alertCopy = HubEvent(
        id: done.id,
        cameraId: done.cameraId,
        kind: done.kind,
        startedAt: done.startedAt,
        hasSnapshot: false,
      );
      final alertJpeg = Uint8List.fromList([9, 9, 9]);

      EventDetailCubit open(
        HubRepository h,
        EventThumbs thumbs, {
        Duration patience = const Duration(seconds: 10),
      }) => EventDetailCubit(
        hub: h,
        thumbs: thumbs,
        event: alertCopy,
        cameraName: 'Porch',
        patience: patience,
      );

      test(
        "the alert's picture shows without the hub, and waits for it",
        () async {
          final thumbs = EventThumbs();
          final fromHelper = Completer<Uint8List?>();
          final silent = _SilentHub();
          thumbs.preview(silent.hubId, alertCopy.id, fromHelper.future);
          final c = open(silent, thumbs);
          expect(c.state.loading, isTrue, reason: 'a picture is on its way');
          expect(c.state.picture, isNull);
          expect(c.state.alertCameraName, 'Porch');
          unawaited(c.start());
          await pumpEventQueue();
          expect(c.state.loading, isTrue);
          fromHelper.complete(alertJpeg);
          await pumpEventQueue();
          // The hub never answered: the alert's picture is there.
          expect(c.state.picture, alertJpeg);
          expect(c.state.previewShown, isTrue);
          expect(c.state.loading, isFalse);
          await c.close();
        },
      );

      test(
        'already there when the page opens, it shows in the first state',
        () async {
          final thumbs = EventThumbs()
            ..preview('hub', alertCopy.id, Future.value(alertJpeg));
          await pumpEventQueue();
          final h = _SilentHub(id: 'hub');
          final c = open(h, thumbs);
          expect(c.state.picture, alertJpeg);
          expect(c.state.loading, isFalse);
          await c.close();
        },
      );

      test("the hub's snapshot replaces it when it comes", () async {
        final thumbs = EventThumbs()
          ..preview(hub.hubId, alertCopy.id, Future.value(alertJpeg));
        await pumpEventQueue();
        final c = open(hub, thumbs);
        expect(c.state.picture, alertJpeg);
        await c.start();
        expect(c.state.event, done);
        expect(c.state.picture, isNot(alertJpeg));
        expect(c.state.previewShown, isFalse);
        expect(c.state.loading, isFalse);
        // Never a stretch with no picture between the two.
        await c.close();
      });

      test(
        'a picture that never came ends in the kind icon, not a wait',
        () async {
          final thumbs = EventThumbs()
            ..preview(hub.hubId, alertCopy.id, Future.value());
          final silent = _SilentHub();
          final c = open(silent, thumbs);
          await c.start().timeout(const Duration(seconds: 1), onTimeout: () {});
          await pumpEventQueue();
          expect(c.state.picture, isNull);
          expect(c.state.loading, isFalse);
          await c.close();
        },
      );

      test('a picture that is too slow stops the wait, and shows when it '
          'comes after all', () async {
        final thumbs = EventThumbs();
        final slow = Completer<Uint8List?>();
        final silent = _SilentHub();
        thumbs.preview(silent.hubId, alertCopy.id, slow.future);
        final c = open(silent, thumbs, patience: Duration.zero);
        expect(c.state.loading, isTrue);
        unawaited(c.start());
        await Future<void>.delayed(const Duration(milliseconds: 20));
        expect(c.state.loading, isFalse);
        slow.complete(alertJpeg);
        await pumpEventQueue();
        expect(c.state.picture, alertJpeg);
        await c.close();
      });

      test("the camera's name is the alert's until the hub says it", () async {
        final c = open(hub, EventThumbs());
        expect(c.state.alertCameraName, 'Porch');
        expect(c.state.camera, isNull);
        expect(c.state.unreached, isFalse);
        await c.start();
        expect(c.state.camera?.id, done.cameraId);
        expect(c.state.unreached, isFalse);
        await c.close();
      });

      test("a hub that doesn't answer ends in unreached, not a wait", () async {
        final c = open(
          _SilentHub(),
          EventThumbs(),
          patience: const Duration(milliseconds: 30),
        );
        unawaited(c.start());
        await Future<void>.delayed(const Duration(milliseconds: 120));
        expect(c.state.camera, isNull);
        expect(c.state.unreached, isTrue);
        expect(c.state.alertCameraName, 'Porch');
        await c.close();
      });

      test('a hub that answers "gone" ends the wait without saying it cannot '
          'be reached', () async {
        final c = open(_SilentHub(reply: _Mode.gone), EventThumbs());
        await c.start();
        expect(c.state.camera, isNull);
        expect(c.state.cameraPending, isFalse, reason: 'nothing spins');
        expect(c.state.unreached, isFalse);
        await c.close();
      });

      test('coming back from the clip page keeps what the page said: the '
          'camera was not reached and nothing spins again', () async {
        final c = open(_SilentHub(reply: _Mode.offline), EventThumbs());
        await c.start();
        expect(c.state.unreached, isTrue);
        expect(c.state.cameraPending, isFalse);
        await c.refreshClip();
        expect(c.state.unreached, isTrue);
        expect(c.state.cameraPending, isFalse);
        expect(c.state.alertCameraName, 'Porch');
        await c.close();
      });

      test(
        "the hub's snapshot is kept when the alert's picture comes late",
        () async {
          final thumbs = EventThumbs();
          final late = Completer<Uint8List?>();
          thumbs.preview(hub.hubId, alertCopy.id, late.future);
          final c = open(hub, thumbs);
          // A list or the picture itself had the snapshot already.
          final snap = await thumbs.load(hub, done.id);
          expect(snap, isNotNull);
          unawaited(c.start());
          await pumpEventQueue();
          late.complete(alertJpeg);
          await pumpEventQueue();
          expect(c.state.picture, snap);
          expect(c.state.previewShown, isFalse);
          await c.close();
        },
      );

      test(
        'says when its first picture showed, once, and from where',
        () async {
          final lines = <String>[];
          final saved = debugPrint;
          debugPrint = (m, {wrapWidth}) => lines.add(m ?? '');
          addTearDown(() => debugPrint = saved);
          List<String> firsts() => lines
              .where((l) => l.startsWith('[event] first picture'))
              .toList();
          var now = DateTime.utc(2026, 12, 20, 12);
          final clock = Clock(() => now);
          // The alert's own picture, on its way: 250 ms after the page.
          final thumbs = EventThumbs();
          final fromHelper = Completer<Uint8List?>();
          final silent = _SilentHub();
          thumbs.preview(silent.hubId, alertCopy.id, fromHelper.future);
          final c = EventDetailCubit(
            hub: silent,
            thumbs: thumbs,
            event: alertCopy,
            clock: clock,
          );
          unawaited(c.start());
          await pumpEventQueue();
          now = now.add(const Duration(milliseconds: 250));
          fromHelper.complete(alertJpeg);
          await pumpEventQueue();
          expect(firsts(), ['[event] first picture in 250 ms, from the alert']);
          await c.close();
          // From the hub: its snapshot, with the event.
          lines.clear();
          now = DateTime.utc(2026, 12, 20, 13);
          final h = EventDetailCubit(
            hub: hub,
            thumbs: EventThumbs(),
            event: done,
            clock: clock,
          );
          await h.start();
          expect(firsts(), ['[event] first picture in 0 ms, from the hub']);
          await h.close();
        },
      );

      test('a hub that says offline ends the same way, and when it is back '
          'the camera comes', () async {
        final away = _SilentHub(reply: _Mode.offline);
        final c = open(away, EventThumbs());
        await c.start();
        expect(c.state.unreached, isTrue);
        away
          ..reply = _Mode.normal
          ..push(const LinkChanged(HubLink.online));
        await pumpEventQueue();
        expect(c.state.camera?.id, done.cameraId);
        expect(c.state.unreached, isFalse);
        await c.close();
      });
    });
  });
}

/// A hub from before `GET /v1/events/{id}`: the route answers 405.
class _OlderHub extends FakeHubRepository {
  _OlderHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<HubEvent>> event(String eventId) async => const Err(
    AppFailure(FailureKind.unknown, status: 405, message: 'Method Not Allowed'),
  );
}

/// A hub that doesn't answer for its events while [away].
class _AwayHub extends FakeHubRepository {
  _AwayHub() : super(clock: testClock, bundle: DiskBundle());

  bool away = true;

  @override
  Future<Result<HubEvent>> event(String eventId) async => away
      ? const Err(AppFailure(FailureKind.offline))
      : await super.event(eventId);
}

enum _Mode { silent, offline, gone, normal }

/// A hub that doesn't answer for the camera and its event: never ([_Mode
/// .silent]), with "can't be reached" ([_Mode.offline]), or as the demo hub.
class _SilentHub extends FakeHubRepository {
  _SilentHub({this.reply = _Mode.silent, String id = 'silent'})
    : _id = id,
      super(clock: testClock, bundle: DiskBundle());

  final String _id;
  _Mode reply;

  @override
  String get hubId => _id;

  @override
  Future<Result<Camera>> camera(String id) async => switch (reply) {
    _Mode.normal => await super.camera(id),
    _Mode.offline => const Err(AppFailure(FailureKind.offline)),
    _Mode.gone => const Err(AppFailure(FailureKind.notFound, status: 404)),
    _Mode.silent => await Completer<Result<Camera>>().future,
  };

  @override
  Future<Result<HubEvent>> event(String eventId) async => switch (reply) {
    _Mode.normal => await super.event(eventId),
    _Mode.offline || _Mode.gone => const Err(AppFailure(FailureKind.offline)),
    _Mode.silent => await Completer<Result<HubEvent>>().future,
  };

  @override
  Future<Result<Uint8List>> eventSnapshot(String eventId) async =>
      const Err(AppFailure(FailureKind.offline));
}
