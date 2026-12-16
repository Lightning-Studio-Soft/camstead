import 'package:camstead/features/plans/domain/recording_examples.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_info.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

void main() {
  test("cloud recording examples land in ADR 0029's tiers", () {
    // $1.29, $3.16 and $34.80 a month, rounded up to the store's tiers.
    expect(exampleTierCents(RecordingExample.events7), 129);
    expect(exampleTierCents(RecordingExample.continuous7), 349);
    expect(exampleTierCents(RecordingExample.hd30), 3499);
    expect(recordingExampleProducts(), {
      'recording.tier.129',
      'recording.tier.349',
      'recording.tier.3499',
    });
  });

  testWidgets("relay explained: direct, relay, what's free, never at home", (
    tester,
  ) async {
    await tester.pumpWidget(
      themedApp(const Scaffold(body: PlanInfoBody(topic: PlanInfo.relay))),
    );
    expect(find.text('Direct when it can'), findsOneWidget);
    expect(find.text('Through our server'), findsOneWidget);
    expect(find.text('1 GB free a month'), findsOneWidget);
    expect(find.text('Never at home'), findsOneWidget);
    expect(find.text('Needs a hub at home'), findsNothing);
  });

  testWidgets('Phone only: relay and backup need a hub; recording uploads', (
    tester,
  ) async {
    for (final topic in [PlanInfo.relay, PlanInfo.backup]) {
      await tester.pumpWidget(
        themedApp(Scaffold(body: PlanInfoBody(topic: topic, phoneOnly: true))),
      );
      expect(find.text('Needs a hub'), findsOneWidget, reason: '$topic');
    }
    // Settings sync is the account's: no hub needed.
    await tester.pumpWidget(
      themedApp(
        const Scaffold(
          body: PlanInfoBody(topic: PlanInfo.sync, phoneOnly: true),
        ),
      ),
    );
    expect(find.text('Needs a hub at home'), findsNothing);

    // Recording: the camera uploads itself, unsealed (ADR 0034).
    await tester.pumpWidget(
      themedApp(
        const Scaffold(
          body: PlanInfoBody(topic: PlanInfo.recording, phoneOnly: true),
        ),
      ),
    );
    expect(find.text('Needs a hub at home'), findsNothing);
    expect(find.text('No hub: the camera uploads'), findsOneWidget);
    expect(find.text('Encrypted on your hub'), findsNothing);
  });
}
