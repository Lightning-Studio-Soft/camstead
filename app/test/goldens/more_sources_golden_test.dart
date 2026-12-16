import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_more_sources.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Add camera for go2rtc's sources (ADR 0091 to 0094): a GoPro's address
/// with no login, a Flussonic server's login, Roborock's sign-in with the
/// camera's pattern and the opt-in, and a Roborock account's vacuums.
class _Seeded extends AddCameraCubit {
  _Seeded(AddCameraState s) : super(fakeHub()) {
    emit(s);
  }
}

void main() {
  final catalog = demoCatalog();
  AddCameraState at(
    AddStep step, {
    required String preset,
    String? host,
    DeviceChannels? device,
  }) {
    final p = catalog.preset(preset)!;
    final brand = catalog.brandOf(p.id);
    return AddCameraState(
      step: step,
      catalog: catalog,
      host: host,
      catalogBrand: brand,
      brandLabel: brand?.name,
      preset: p,
      device: device,
      selected: {
        for (final c in device?.channels ?? const <DeviceChannel>[]) c.channel,
      },
    );
  }

  void golden(
    String name,
    AddCameraState state, {
    Size size = const Size(390, 1000),
  }) => screenGolden(
    name,
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: size,
      providers: [BlocProvider<AddCameraCubit>(create: (_) => _Seeded(state))],
      const AddCameraView(),
    ),
  );

  golden(
    'add camera gopro',
    at(AddStep.preset, preset: 'gopro', host: '172.24.106.51:8080'),
  );
  golden(
    'add camera flussonic server',
    at(AddStep.preset, preset: 'flussonic', host: '192.168.1.8'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera roborock sign in',
    at(AddStep.signIn, preset: 'roborock'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera roborock vacuums',
    at(
      AddStep.channels,
      preset: 'roborock',
      device: DemoMoreSources.roborock(),
    ),
    size: const Size(390, 800),
  );
}
