import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:camstead/features/events/presentation/screens/event_detail_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_video.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededDetail extends EventDetailCubit {
  _SeededDetail(HubRepository hub, EventDetailState s)
    : super(hub: hub, thumbs: EventThumbs(), event: s.event) {
    emit(s);
  }
}

/// The event page opened from an alert (2026-12-20): what the alert had at
/// once, a spinner for what the hub hasn't said, and offline when it can't.
void main() {
  late FakeHubRepository hub;
  late HubEvent alertCopy;
  late EventDetailState waiting;

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
    FakeVideoPlatform.install();
    final event = DemoHub.events(testNow)
        .firstWhere((e) => e.hasClip && e.hasSnapshot && e.kind == 'person');
    // What the push carried: no end, no clip, no picture in the event.
    alertCopy = HubEvent(
      id: event.id,
      cameraId: event.cameraId,
      kind: event.kind,
      startedAt: event.startedAt,
      hasSnapshot: false,
    );
    waiting = EventDetailState(
      event: alertCopy,
      alertCameraName: 'Front Door',
      previewShown: false,
    );
  });
  tearDownAll(GetIt.I.reset);

  Widget page(ThemeSpec spec, double scale, EventDetailState s) => phone(
    spec: spec,
    scale: scale,
    providers: [
      BlocProvider<EventDetailCubit>(create: (_) => _SeededDetail(hub, s)),
    ],
    EventDetailView(hub: hub, heroScope: 'golden', autoplay: false),
  );

  // Just opened: the picture and the camera are on their way.
  screenGolden(
    'event alert waiting',
    (spec, scale) => page(spec, scale, waiting),
    pump: precacheThenPump(8),
  );

  // The alert's picture and name are there; the hub hasn't answered.
  screenGolden(
    'event alert picture',
    (spec, scale) => page(
      spec,
      scale,
      waiting.copyWith(
        picture: assetBytes(
          DemoHub.eventAsset(alertCopy.cameraId, alertCopy.kind),
        ),
        previewShown: true,
        loading: false,
      ),
    ),
    pump: precacheThenPump(8),
  );

  // The hub can't be reached: no wait, the kind's icon and one line.
  screenGolden(
    'event alert offline',
    (spec, scale) => page(
      spec,
      scale,
      waiting.copyWith(loading: false, unreached: true, cameraPending: false),
    ),
    pump: precacheThenPump(8),
  );
}
