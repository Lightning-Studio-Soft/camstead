import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';

/// Cloud recording on Plans, before any camera is set up: a typical camera
/// priced the plan builder's way (ADR 0029's examples: 3 Mbps HD, 1 Mbps
/// standard, 50 events of 25 s a day), shown at its store tier's price. A
/// real camera is priced from its own measured video when it's set up.
enum RecordingExample {
  /// Event clips in standard quality, kept 7 days.
  events7,

  /// Around the clock in standard quality, 7 days.
  continuous7,

  /// Around the clock in HD, 30 days.
  hd30,
}

const typicalCamera = CameraUsage(
  mainBps: 3000000,
  subBps: 1000000,
  eventsPerDay: 50,
  eventSecondsPerDay: 1250,
  awayPermille: 0,
);

List<StreamPlan> examplePlan(RecordingExample e) => switch (e) {
  RecordingExample.events7 => const [
    StreamPlan(
      stream: StreamKind.sub,
      record: RecordWhat.events,
      retentionDays: 7,
    ),
  ],
  RecordingExample.continuous7 => const [
    StreamPlan(
      stream: StreamKind.sub,
      record: RecordWhat.continuous,
      retentionDays: 7,
    ),
  ],
  RecordingExample.hd30 => const [
    StreamPlan(
      stream: StreamKind.main,
      record: RecordWhat.continuous,
      retentionDays: 30,
    ),
  ],
};

/// The store tier (cents) the example costs a month: its quote, rounded up.
int exampleTierCents(RecordingExample e) =>
    tierFor(recordingQuote(examplePlan(e), typicalCamera).priceCents) ??
    tiersCents.last;

/// The tier products Plans loads to show the examples in the store's price.
Set<String> recordingExampleProducts() => {
  for (final e in RecordingExample.values)
    recordingProductId(exampleTierCents(e)),
};
