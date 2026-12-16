import 'package:camstead/core/hub/demo_camera_settings.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_controls_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class SeededControls extends CameraControlsCubit {
  SeededControls(HubRepository hub, String section)
    : super(hub, DemoHub.livingId, section) {
    emit(
      CameraControlsState(
        loading: false,
        settings: demoCameraSettings(section),
      ),
    );
  }
}

void main() {
  screenGolden(
    'camera settings index',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      const CameraControlsIndex(
        cameraId: DemoHub.livingId,
        cameraName: 'Living room',
      ),
    ),
  );
  for (final section in cameraSettingsSections) {
    screenGolden(
      'camera settings $section',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<CameraControlsCubit>(
            create: (_) => SeededControls(fakeHub(), section),
          ),
        ],
        CameraControlsView(section: section),
      ),
    );
  }
}
