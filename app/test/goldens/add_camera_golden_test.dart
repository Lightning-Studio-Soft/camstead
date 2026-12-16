import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Phase 3 (ADR 0024): adding a Reolink NVR. Its cameras, to choose from:
/// one already on the hub, one offline, a battery camera not chosen yet;
/// then the cameras it added.
void main() {
  late AddCameraCubit picker;
  late AddCameraCubit done;
  late AddCameraCubit one;

  setUpAll(() async {
    final hub = fakeHub();
    // The Back Garden camera is on the hub already.
    final first = AddCameraCubit(hub)..manual(DemoHub.nvrHost);
    await first.submit(username: 'admin', password: 'pw');
    first
      ..toggle(0)
      ..toggle(2);
    await first.addChannels();
    await first.close();

    picker = AddCameraCubit(hub)..manual(DemoHub.nvrHost);
    await picker.submit(username: 'admin', password: 'pw');
    picker.toggle(2);

    done = AddCameraCubit(fakeHub())..manual(DemoHub.nvrHost);
    await done.submit(username: 'admin', password: 'pw');
    await done.addChannels();

    one = AddCameraCubit(fakeHub())..manual('192.0.2.40');
    await one.submit(username: 'admin', password: 'pw');
  });
  tearDownAll(() async {
    await picker.close();
    await done.close();
    await one.close();
  });

  screenGolden(
    'add camera nvr channels',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [BlocProvider<AddCameraCubit>.value(value: picker)],
      const AddCameraView(),
    ),
  );

  // One camera: tuning it is the second, quiet choice (ADR 0123).
  screenGolden(
    'add camera done',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [BlocProvider<AddCameraCubit>.value(value: one)],
      const AddCameraView(),
    ),
  );
  screenGolden(
    'add camera nvr done',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [BlocProvider<AddCameraCubit>.value(value: done)],
      const AddCameraView(),
    ),
  );
}
