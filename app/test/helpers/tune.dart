import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/presentation/cubit/busy_camera_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_cubit.dart';

import 'fakes.dart';

/// "Tune this camera" resting on one of its states.
class SeededTune extends TuneCubit {
  SeededTune(HubRepository hub, TuneState s)
    : super(hub, s.camera?.id ?? DemoHub.livingId) {
    emit(s);
  }
}

class SeededBusy extends BusyCameraCubit {
  SeededBusy(HubRepository hub, BusyCamera busy)
    : super(hub, TuneLog(hubId: hub.hubId, clock: testClock)) {
    emit(busy);
  }
}

/// Every step as the demo home's cameras show it, with something changed in
/// each: the living room's own settings, and the front door's by the hub.
Future<Map<String, TuneState>> tuneStates() async {
  final hub = fakeHub()..cloudAiOn = true;
  final own = await _loaded(hub, DemoHub.livingId);
  final states = {'kinds': own.state};
  own.setDescribe(AiDescribe.people);
  await own.confirm();
  // Everything from the carpet down, and people in a part of it.
  own
    ..fill(on: false)
    ..stroke(4, 35, 86, 35, 8, 14)
    ..pick(Detection.motion, on: false)
    ..pick(Detection.pet, on: false)
    ..fill(on: false)
    ..stroke(24, 30, 46, 34, 9, 12);
  states['area people'] = own.state;
  own
    ..pick(Detection.motion, on: true)
    ..pick(Detection.pet, on: true);
  states['area'] = own.state;
  await own.confirm();
  own.setSensitivity(Detection.motion, 30);
  states['sensitivity'] = own.state;
  await own.confirm();
  states['done'] = own.state;
  await own.close();

  final plain = fakeHub();
  final byHub = await _loaded(plain, DemoHub.doorId);
  states['hub area'] = byHub.state;
  byHub.skip();
  states['hub sensitivity'] = byHub.state;
  await byHub.close();
  return states;
}

Future<TuneCubit> _loaded(FakeHubRepository hub, String id) async {
  final cubit = TuneCubit(hub, id);
  await cubit.load();
  // The picture comes after the settings.
  while (cubit.state.picture == null) {
    await Future<void>.delayed(const Duration(milliseconds: 5));
  }
  return cubit;
}
