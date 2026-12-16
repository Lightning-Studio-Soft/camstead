import 'package:camstead/core/router/routes.dart';

import 'journey.dart';
import 'setup.dart';
import 'walk.dart';

/// History, events and clips.
final List<Journey> historyJourneys = [
  const Journey('history-open-clip', _openClip, area: 'History'),
];

/// A clip opens from History, and from History reached through a stale
/// event or clip link (which lands there): no two Heroes share a tag.
Future<void> _openClip(Walk w) async {
  await ownerHome(w);
  final clip = await _firstClip(w);
  w.step('open the clip from History');
  await w.go(AppRoutes.history);
  await _tapClip(w, clip);
  for (final link in [AppRoutes.event('gone'), AppRoutes.clip('gone')]) {
    w.step('open the clip from History, through $link');
    await w.go(AppRoutes.cameras);
    await w.open(link);
    await _tapClip(w, clip);
  }
}

Future<String> _firstClip(Walk w) async {
  String? clip;
  await w.until('a clip', () async {
    final e = (await w.sessions.active!.events()).valueOrNull?.events;
    clip = e?.map((e) => e.clipId).nonNulls.firstOrNull;
    return clip != null;
  }, seconds: 90);
  return clip!;
}

Future<void> _tapClip(Walk w, String clip) async {
  await w.tap('clip.$clip', seconds: 60);
  await w.see('clip.play', seconds: 30);
  await w.back();
  await w.see('clip.$clip');
}
