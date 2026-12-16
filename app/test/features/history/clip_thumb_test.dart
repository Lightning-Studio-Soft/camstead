import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A hub that has a picture for any clip that says it has one.
class _PictureHub extends FakeHubRepository {
  _PictureHub() : super(clock: testClock, bundle: DiskBundle());

  final asked = <String>[];

  /// A 1×1 PNG.
  static final Uint8List picture = base64Decode(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=',
  );

  @override
  Future<Result<Uint8List>> clipThumbnail(String clipId) async {
    asked.add(clipId);
    return Ok(picture);
  }
}

void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  HubClip recording({required bool picture}) => HubClip(
    id: 'ongoing',
    cameraId: 'door',
    startedAt: testNow,
    durationMs: 4000,
    sizeBytes: 1000,
    kinds: const [Detection.person],
    recording: true,
    hasThumbnail: picture,
  );

  // History's tile for a clip still recording (v1 final pass): the film
  // icon only while the hub has no picture; once its event has one, the
  // next update of the clip says so and the tile shows it.
  testWidgets('a recording clip shows its picture once the hub has one', (
    tester,
  ) async {
    final hub = _PictureHub();
    Widget tile(HubClip clip) => themedApp(
      SizedBox(
        width: 320,
        height: 180,
        child: ClipThumb(hub: hub, clip: clip),
      ),
    );

    await tester.pumpWidget(tile(recording(picture: false)));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('none')), findsOneWidget);
    expect(hub.asked, isEmpty);

    await tester.pumpWidget(tile(recording(picture: true)));
    await tester.pumpAndSettle();
    expect(hub.asked, ['ongoing']);
    expect(find.byKey(const ValueKey('img')), findsOneWidget);
    expect(find.byKey(const ValueKey('none')), findsNothing);
  });
}
