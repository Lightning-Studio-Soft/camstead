import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

void main() {
  late FakeHubRepository hub;
  late HubClip clip;
  late RecordingSharer sharer;

  setUp(() async {
    hub = fakeHub();
    sharer = RecordingSharer();
    clip = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
  });

  ClipPlayerCubit player([FakeHubRepository? h]) =>
      ClipPlayerCubit(hub: h ?? hub, sharer: sharer, clip: clip);

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'downloads the video with progress, then it is ready',
    build: player,
    act: (c) => c.start(),
    verify: (c) {
      expect(c.state.load, ClipLoad.ready);
      expect(c.state.source, isA<ClipAsset>());
      expect(c.state.progress, 1);
    },
  );

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'Save keeps it forever; again lets it expire',
    build: player,
    act: (c) async {
      await c.toggleSaved();
      expect(c.state.clip.kept, isTrue);
      expect(c.state.clip.expiresAt, isNull);
      expect(c.state.effect, ClipEffect.saved);
      await c.toggleSaved();
    },
    verify: (c) {
      expect(c.state.clip.kept, isFalse);
      expect(c.state.clip.expiresAt, isNotNull);
      expect(c.state.effect, ClipEffect.unsaved);
      expect(c.state.busy, isFalse);
    },
  );

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'rename trims, caps at 80 characters; empty clears; same is a no-op',
    build: player,
    act: (c) async {
      await c.rename('  ${'a' * 100}  ');
      expect(c.state.clip.title, 'a' * ClipPlayerCubit.maxTitle);
      final id = c.state.effectId;
      await c.rename('a' * 90);
      expect(c.state.effectId, id, reason: 'nothing changed');
      await c.rename('');
    },
    verify: (c) {
      expect(c.state.clip.title, isNull);
      expect(c.state.effect, ClipEffect.renamed);
    },
  );

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'trim as new keeps this clip and reports the snapped length',
    build: player,
    act: (c) => c.trim(startMs: 2400, endMs: 6600, saveAsNew: true),
    verify: (c) {
      expect(c.state.effect, ClipEffect.trimmed);
      expect(c.state.trimmed?.id, isNot(clip.id));
      expect(c.state.trimmed?.durationMs, 5000, reason: '2–7 s, keyframes');
      expect(c.state.trimmed?.kept, isTrue);
      expect(c.state.clip.id, clip.id);
    },
  );

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'trim in place replaces it and fetches the new video',
    build: player,
    act: (c) async {
      await c.start();
      await c.trim(startMs: 1000, endMs: 5000, saveAsNew: false);
    },
    verify: (c) {
      expect(c.state.clip.id, clip.id);
      expect(c.state.clip.durationMs, 4000);
      final source = c.state.source! as ClipAsset;
      expect(source.endMs! - source.startMs, 4000);
      expect(c.state.load, ClipLoad.ready);
    },
  );

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'share hands the downloaded video to the share sheet',
    build: player,
    act: (c) async {
      await c.start();
      await c.share();
    },
    verify: (_) => expect(sharer.shared, ['camstead-${clip.id}.mp4']),
  );

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'the owner deletes it',
    build: player,
    act: (c) => c.delete(),
    verify: (c) async {
      expect(c.state.effect, ClipEffect.deleted);
      final left = (await hub.clips(limit: 200)).valueOrNull!.clips;
      expect(left.any((x) => x.id == clip.id), isFalse);
    },
  );

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'a member cannot delete',
    build: () => player(fakeHub(role: HubRole.member)),
    act: (c) => c.delete(),
    verify: (c) {
      expect(c.state.effect, ClipEffect.failed);
      expect(c.state.failure?.kind, FailureKind.forbidden);
    },
  );

  test(
    'a recording that finishes is fetched again; deleted elsewhere closes',
    () async {
      final c = player();
      hub.push(ClipChanged(clip.copyWith(recording: true)));
      await c.start();
      await Future<void>.delayed(Duration.zero);
      expect(c.state.clip.recording, isTrue);
      hub.push(ClipChanged(clip.copyWith(recording: false, durationMs: 12000)));
      await Future<void>.delayed(Duration.zero);
      expect(c.state.clip.recording, isFalse);
      expect(c.state.load, ClipLoad.ready);
      hub.push(ClipRemoved(clip.id));
      await Future<void>.delayed(Duration.zero);
      expect(c.state.effect, ClipEffect.deleted);
      await c.close();
    },
  );

  // Removing a camera removes its clips, and the hub says so for each
  // before the removal answers: "Camera removed", not "Clip deleted"
  // (seen in the v1 Linux journey, 2026-12-04).
  test('its camera removed: says so, not Clip deleted', () async {
    final c = player();
    await c.start();
    // The hub's clip message first: the camera is already gone.
    expect((await hub.removeCamera(clip.cameraId)).isOk, isTrue);
    await c.close();

    final again = player();
    await again.start();
    hub.push(ClipRemoved(clip.id));
    await Future<void>.delayed(const Duration(seconds: 1));
    expect(again.state.effect, ClipEffect.cameraRemoved);
    await again.close();
  });

  test('its camera removed here: closes once, saying so', () async {
    final c = player();
    await c.start();
    final effects = <ClipEffect?>[];
    final sub = c.stream.listen((s) => effects.add(s.effect));
    await hub.removeCamera(clip.cameraId);
    hub.push(ClipRemoved(clip.id));
    await Future<void>.delayed(const Duration(seconds: 1));
    expect(effects.whereType<ClipEffect>(), [ClipEffect.cameraRemoved]);
    await sub.cancel();
    await c.close();
  });

  blocTest<ClipPlayerCubit, ClipPlayerState>(
    'speed switches between 1× and 2×',
    build: player,
    act: (c) => c.setSpeed(2),
    expect: () => [isA<ClipPlayerState>().having((s) => s.speed, 'speed', 2)],
  );
}
