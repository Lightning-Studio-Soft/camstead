import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/local_ai/presentation/cubit/camera_ai_cubit.dart';
import 'package:camstead/features/local_ai/presentation/screens/camera_ai_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _Seeded extends CameraAiCubit {
  _Seeded(HubRepository hub, CameraAiState s) : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

Widget _screen(CameraAiState s) => BlocProvider<CameraAiCubit>(
  create: (_) => _Seeded(fakeHub(), s),
  child: const CameraAiView(),
);

/// Camera settings → Hub AI (ADR 0113, 2026-12-05): on, off, and a hub
/// from before it.
void main() {
  void golden(String name, CameraAiState s) => screenGolden(
    name,
    (spec, scale) => phone(spec: spec, scale: scale, _screen(s)),
  );

  golden(
    'camera ai on',
    const CameraAiState(loading: false, settings: CameraAi(on: true)),
  );
  golden(
    'camera ai off',
    const CameraAiState(loading: false, settings: CameraAi(on: false)),
  );
  golden(
    'camera ai old hub',
    const CameraAiState(
      loading: false,
      failure: AppFailure(FailureKind.notFound),
    ),
  );
}
