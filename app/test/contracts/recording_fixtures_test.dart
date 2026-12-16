import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:flutter_test/flutter_test.dart';

/// contracts/fixtures/recording/manifest.json: the cloud recording shapes the
/// app reads and sends round-trip unchanged (the cloud and the hub check the
/// same files from Rust).
final Map<String, Json Function(Json)> roundTrips = {
  'StreamPlan': (j) => StreamPlan.fromJson(j).toJson(),
  'CameraUsage': (j) => CameraUsage.fromJson(j).toJson(),
  'RecordingCameraRequest': (j) => RecordingCameraRequest.fromJson(j).toJson(),
  'RecordingEntitlement': (j) => RecordingEntitlement.fromJson(j).toJson(),
  'ClipKey': (j) => ClipKey.fromJson(j).toJson(),
  'ClipKeys': (j) => ClipKeys.fromJson(j).toJson(),
};

/// Hub ↔ cloud shapes, vectors and the sealed clips: not the app's (the
/// hub opens them; `SealedToKey` is also checked in Dart by
/// test/features/cloud_recording/clip_keys_test.dart).
const notTheApps = {
  'HubRecordingRequest',
  'HubRecording',
  'PriceVectors',
  'Sealed',
  'SealedToKey',
};

Object? normalize(Object? v) => switch (v) {
  final Map<dynamic, dynamic> m => {
    for (final e in m.entries) e.key as String: normalize(e.value),
  },
  final List<dynamic> l => l.map(normalize).toList(),
  final num n => n.toDouble(),
  _ => v,
};

Json _read(String name) => asJson(
  jsonDecode(File('../contracts/fixtures/recording/$name').readAsStringSync()),
);

void main() {
  final manifest = _read('manifest.json');

  test('every fixture file is listed in the manifest', () {
    final files = Directory('../contracts/fixtures/recording')
        .listSync()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'manifest.json');
    expect(files.where((f) => !manifest.containsKey(f)), isEmpty);
  });

  for (final MapEntry(key: file, value: type as String) in manifest.entries) {
    if (notTheApps.contains(type) || type == 'Entitlements') continue;
    test('$file ($type) round-trips', () {
      final json = _read(file);
      final rt = roundTrips[type];
      expect(rt, isNotNull, reason: 'No Dart model for "$type" ($file)');
      expect(normalize(rt!(json)), normalize(json));
    });
  }

  test('the entitlements carry the recording plans', () {
    final j = _read('entitlements_with_recording.json');
    final plus = Entitlements.fromJson(j);
    expect(plus.plan, Plan.plus);
    final rec = RecordingEntitlement.fromJson(asJson(j['recording']));
    expect(rec.cameras.single.name, 'Porch');
    expect(rec.cameras.single.state, CameraPlanState.active);
    expect(rec.subscription!.isPaid, isTrue);
    expect(rec.paidProduct, 'recording.tier.349');
    expect(normalize(rec.toJson()), normalize(j['recording']));
  });

  test('an active camera, a pending one and an ended one', () {
    final e = RecordingEntitlement.fromJson(_read('entitlement.json'));
    final [porch, garage, yard] = e.cameras;
    expect(porch.state, CameraPlanState.active);
    expect(porch.askedStreams, porch.pending!.streams, reason: 'its upgrade');
    expect(garage.state, CameraPlanState.pending);
    expect(garage.askedCents, 129);
    expect(yard.state, CameraPlanState.ended);
    expect(yard.askedCents, 0);
    expect(yard.deleteAt!.difference(yard.endedAt!), const Duration(days: 30));
    // The total is what's asked; it needs the next tier up.
    final asked = e.cameras.fold(0, (s, c) => s + c.askedCents);
    expect(asked, e.totalCents);
    expect(recordingProductId(tierFor(e.totalCents)!), e.product);
    expect(e.subscription!.budgetCents, 399);
  });

  test('an empty account omits the totals', () {
    expect(const RecordingEntitlement().toJson(), {'cameras': <Object>[]});
    expect(
      RecordingEntitlement.fromJson(_read('entitlement_empty.json')),
      const RecordingEntitlement(),
    );
  });
}
