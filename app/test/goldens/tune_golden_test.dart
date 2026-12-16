import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/detection/presentation/cubit/busy_camera_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_cubit.dart';
import 'package:camstead/features/detection/presentation/screens/tune_screen.dart';
import 'package:camstead/features/detection/presentation/widgets/busy_camera_row.dart';
import 'package:camstead/features/local_ai/presentation/widgets/describe_choice.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';
import '../helpers/tune.dart';

/// "Tune this camera" (ADR 0123): each step, on the camera's own settings
/// and on the hub's, and the quiet row that offers it.
void main() {
  late Map<String, TuneState> states;
  setUpAll(() async => states = await tuneStates());

  Widget guide(String name) => BlocProvider<TuneCubit>(
    create: (_) => SeededTune(fakeHub(), states[name]!),
    child: const TuneView(),
  );

  for (final (name, height) in [
    ('kinds', 1000.0),
    ('area', 844.0),
    ('area people', 844.0),
    ('sensitivity', 844.0),
    ('done', 844.0),
    ('hub area', 844.0),
    ('hub sensitivity', 844.0),
  ]) {
    screenGolden(
      'tune $name',
      (spec, scale) =>
          phone(spec: spec, scale: scale, size: Size(390, height), guide(name)),
    );
  }
  for (final name in ['kinds', 'area']) {
    wideGolden(
      'tune $name',
      (w) => wide(spec: w.spec, scale: w.scale, size: w.size, guide(name)),
    );
  }
  desktopGolden(
    'tune area',
    (w) => wide(spec: w.spec, scale: w.scale, size: w.size, guide('area')),
  );

  screenGolden(
    'tune rows',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: Size(390, scale > 1 ? 900 : 560),
      providers: [
        BlocProvider<BusyCameraCubit>(
          create: (_) => SeededBusy(
            fakeHub(),
            const BusyCamera(
              id: DemoHub.doorId,
              name: 'Front Door',
              events: 412,
            ),
          ),
        ),
      ],
      Scaffold(
        body: ListView(
          padding: const EdgeInsets.all(CsSpace.screen),
          children: [
            const BusyCameraView(),
            const BusyCameraView(named: false),
            DescribeChoice(selected: AiDescribe.vehicles, onChanged: (_) {}),
          ],
        ),
      ),
    ),
  );
}
