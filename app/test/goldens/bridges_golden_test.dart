import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_bridges.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Add camera for the bridges (ADR 0074 to 0078) and the LAN protocols
/// (ADR 0079 to 0081): Home Assistant's server and token (refused), a
/// Synology's server and user, a Kasa camera's TP-Link login, a DoorBird's
/// user, an ESeeCloud recorder's admin login, and a server's cameras to
/// choose from.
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
    AppFailure? failure,
    DeviceChannels? device,
  }) {
    final p = catalog.preset(preset)!;
    final brand = catalog.brandOf(p.id);
    return AddCameraState(
      step: step,
      catalog: catalog,
      host: host,
      failure: failure,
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
    'add camera home assistant token refused',
    at(
      AddStep.preset,
      preset: 'home-assistant',
      host: 'homeassistant.local:8123',
      failure: const AppFailure(
        FailureKind.cameraAuthFailed,
        code: 'camera_auth_failed',
      ),
    ),
  );
  golden(
    'add camera synology server',
    at(AddStep.preset, preset: 'synology-surveillance', host: '192.168.1.5'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera kasa',
    at(AddStep.preset, preset: 'kasa', host: '192.168.1.80'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera doorbird',
    at(AddStep.preset, preset: 'doorbird', host: '192.168.1.81'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera eseecloud',
    at(AddStep.preset, preset: 'eseecloud', host: '192.168.1.70'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera bridge channels',
    at(
      AddStep.channels,
      preset: 'frigate',
      host: '192.168.1.9:8971',
      device: DemoBridges.listing('frigate'),
    ),
    size: const Size(390, 800),
  );
}
