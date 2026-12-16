import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

void main() {
  test('every demo event with video belongs to a clip, newest first', () async {
    final hub = fakeHub();
    final page = (await hub.clips(limit: 200)).valueOrNull!;
    final withClip = DemoHub.events(testNow).where((e) => e.hasClip).toList();
    expect(page.clips.map((c) => c.id), withClip.map((e) => e.clipId));
    expect(page.clips.every((c) => c.expiresAt != null && !c.kept), isTrue);
  });

  test('keep, rename, trim as new; storage counts kept clips', () async {
    final hub = fakeHub();
    final first = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
    final kept = (await hub.updateClip(
      first.id,
      const ClipPatch(kept: true, title: 'Cat'),
    )).valueOrNull!;
    expect(kept.kept, isTrue);
    expect(kept.expiresAt, isNull);
    expect(kept.title, 'Cat');
    final cleared = (await hub.updateClip(
      first.id,
      const ClipPatch(title: ''),
    )).valueOrNull!;
    expect(cleared.title, isNull);
    final bad = await hub.trimClip(
      first.id,
      const TrimRequest(startMs: 5000, endMs: 1000),
    );
    expect(bad.failureOrNull?.kind, FailureKind.invalidRequest);
    // Cuts round outwards to keyframes (one a second), like the hub.
    final trimmed = (await hub.trimClip(
      first.id,
      const TrimRequest(startMs: 1200, endMs: 3800),
    )).valueOrNull!;
    expect(trimmed.id, isNot(first.id));
    expect(trimmed.durationMs, 3000);
    expect(trimmed.kept, isTrue);
    expect(trimmed.expiresAt, isNull);
    final saved = (await hub.clips(kept: true)).valueOrNull!.clips;
    expect(saved.map((c) => c.id), containsAll([first.id, trimmed.id]));
    final storage = (await hub.storage()).valueOrNull!;
    expect(storage.keptCount, 2);
    expect(storage.retentionDays, 30);
    // The new clip plays its window of the bundled video.
    final source = (await hub.clipVideo(trimmed)).valueOrNull!;
    expect(source, isA<ClipAsset>());
    expect((source as ClipAsset).startMs, 1000);
    expect(source.endMs, 4000);
    expect((await hub.clipThumbnail(trimmed.id)).valueOrNull, isNotEmpty);
  });

  test(
    'deleting a clip tells listeners; its events keep the snapshot only',
    () async {
      final hub = fakeHub();
      final event = DemoHub.events(testNow).firstWhere((e) => e.hasClip);
      final updates = <HubUpdate>[];
      hub.updates.listen(updates.add);
      await hub.deleteClip(event.clipId!);
      await Future<void>.delayed(Duration.zero);
      expect(updates, contains(ClipRemoved(event.clipId!)));
      final page = (await hub.events(limit: 200)).valueOrNull!;
      final after = page.events.firstWhere((e) => e.id == event.id);
      expect(after.hasClip, isFalse);
      expect(after.clipId, isNull);
      expect(after.hasSnapshot, event.hasSnapshot);
    },
  );

  test('a recording clip cannot be trimmed until it finishes', () async {
    final hub = fakeHub();
    final clip = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
    hub.push(ClipChanged(clip.copyWith(recording: true)));
    final r = await hub.trimClip(
      clip.id,
      const TrimRequest(startMs: 0, endMs: 2000),
    );
    expect(r.failureOrNull?.kind, FailureKind.clipRecording);
  });

  test('downloads report progress; a member cannot delete clips', () async {
    final hub = fakeHub(role: HubRole.member);
    final clip = (await hub.clips(limit: 1)).valueOrNull!.clips.single;
    final progress = <double>[];
    await hub.clipVideo(clip, onProgress: progress.add);
    expect(progress, isNotEmpty);
    final r = await hub.deleteClip(clip.id);
    expect(r.failureOrNull?.kind, FailureKind.forbidden);
  });
}
