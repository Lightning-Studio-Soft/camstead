import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_xprotect.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Add camera for Milestone XProtect (ADR 0098): the server's form with
/// the XProtect user, and its cameras as channels.
class _Seeded extends AddCameraCubit {
  _Seeded(AddCameraState s) : super(fakeHub()) {
    emit(s);
  }
}

void main() {
  final catalog = demoCatalog();
  AddCameraState at(AddStep step, {String? host, DeviceChannels? device}) {
    final p = catalog.preset('xprotect')!;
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
        for (final c in device?.channels ?? const <DeviceChannel>[])
          if (c.online) c.channel,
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
    'add camera xprotect server',
    at(AddStep.preset, host: '192.168.1.20'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera xprotect cameras',
    at(AddStep.channels, device: DemoXprotect.cameras()),
    size: const Size(390, 800),
  );
}
