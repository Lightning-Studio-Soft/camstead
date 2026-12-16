import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/timeline_player.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_video.dart';
import '../../helpers/themed.dart';

void main() {
  // History → Day plays the hub's 24/7 minutes, which carry the camera's
  // sound since ADR 0040. The player used to mute every one, with no way
  // to hear them (2026-10-17, iOS Simulator QA).
  testWidgets('the Day player plays a minute with its sound', (tester) async {
    final video = FakeVideoPlatform.install();
    await tester.pumpWidget(
      themedApp(
        const Center(
          child: SizedBox(
            width: 320,
            height: 180,
            child: TimelinePlayer(source: ClipFile('/tmp/minute.mp4')),
          ),
        ),
      ),
    );
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(video.calls, contains('play'));
    expect(video.volumes, isNot(contains(0.0)));
    expect(video.volumes.lastOrNull ?? 1.0, 1.0);
  });
}
