import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/widgets/event_picture.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A hub whose snapshot comes when the test says.
class _SlowSnapshot extends FakeHubRepository {
  _SlowSnapshot() : super(clock: testClock, bundle: DiskBundle());

  final theSnapshot = Completer<Result<Uint8List>>();

  @override
  Future<Result<Uint8List>> eventSnapshot(String eventId) => theSnapshot.future;
}

void main() {
  final hubsPicture = assetBytes('assets/demo/door_person.png');
  final alertsPicture = assetBytes('assets/demo/yard_person.png');
  final event = HubEvent(
    id: 'e1',
    cameraId: 'door',
    kind: 'person',
    startedAt: testNow,
    hasSnapshot: true,
  );

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Uint8List shown(WidgetTester tester) {
    final image = tester.widget<Image>(find.byType(Image));
    final provider = image.image;
    final memory = provider is ResizeImage ? provider.imageProvider : provider;
    return (memory as MemoryImage).bytes;
  }

  testWidgets("a late alert picture never takes the place of the hub's "
      'snapshot, which the picture fetched itself', (tester) async {
    final hub = _SlowSnapshot();
    Widget page({Uint8List? initial, bool preview = false}) => themedApp(
      EventPicture(
        hub: hub,
        event: event,
        initial: initial,
        preview: preview,
        waiting: initial == null,
      ),
    );
    await tester.pumpWidget(page());
    hub.theSnapshot.complete(Ok(hubsPicture));
    await tester.pump();
    expect(shown(tester), hubsPicture);
    // The alert's picture, late: the page hands it down as a preview.
    await tester.pumpWidget(page(initial: alertsPicture, preview: true));
    expect(shown(tester), hubsPicture);
  });

  testWidgets("the hub's snapshot still takes the place of the alert's "
      'picture', (tester) async {
    final hub = _SlowSnapshot();
    Widget page(Uint8List initial, {required bool preview}) => themedApp(
      EventPicture(hub: hub, event: event, initial: initial, preview: preview),
    );
    await tester.pumpWidget(page(alertsPicture, preview: true));
    expect(shown(tester), alertsPicture);
    await tester.pumpWidget(page(hubsPicture, preview: false));
    expect(shown(tester), hubsPicture);
  });
}
