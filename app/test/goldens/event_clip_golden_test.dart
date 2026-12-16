import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:camstead/features/events/presentation/screens/event_detail_screen.dart';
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

/// The event page (2026-12-10): its clip with History's
/// controls, and Open clip over the picture.
void main() {
  late FakeHubRepository hub;
  late EventDetailState before;

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
    // Videos open at once and draw nothing: the picture shows through.
    FakeVideoPlatform.install();
    final event = DemoHub.events(testNow)
        .firstWhere((e) => e.hasClip && e.hasSnapshot);
    before = EventDetailState(
      event: event,
      camera: DemoHub.cameras(testNow)
          .firstWhere((c) => c.id == event.cameraId),
      picture: assetBytes(DemoHub.eventAsset(event.cameraId, event.kind)),
      loading: false,
      clipInfo: (await hub.clip(event.clipId!)).valueOrNull,
    );
  });
  tearDownAll(GetIt.I.reset);

  // Before Play: Play in the middle, Open clip in the corner.
  screenGolden(
    'event clip',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<EventDetailCubit>(
          create: (_) => _SeededDetail(hub, before),
        ),
      ],
      EventDetailView(hub: hub, heroScope: 'golden'),
    ),
  );

  // Playing (paused here): the scrubber, play and 1×/2× under it.
  screenGolden(
    'event clip playing',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<EventDetailCubit>(
          create: (_) => _SeededDetail(
            hub,
            before.copyWith(
              clipStatus: ClipStatus.ready,
              clip: ClipAsset(
                DemoHub.clipAsset(before.event.cameraId, before.event.kind)!,
              ),
            ),
          ),
        ),
      ],
      EventDetailView(hub: hub, heroScope: 'golden', autoplay: false),
    ),
    pump: precacheThenPump(8),
  );
}
