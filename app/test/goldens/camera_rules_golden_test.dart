import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/camera_rules/presentation/cubit/camera_rules_cubit.dart';
import 'package:camstead/features/camera_rules/presentation/screens/camera_rules_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _Seeded extends CameraRulesCubit {
  _Seeded(HubRepository hub, CameraRulesState s) : super(hub, DemoHub.yardId) {
    emit(s);
  }
}

/// Camera settings → Camera's own rules (ADR 0042): the Backyard's two
/// rules, one switching; and a camera with none, as an admin reads it.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'camera rules',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 640),
      providers: [
        BlocProvider<CameraRulesCubit>(
          create: (_) => _Seeded(
            fakeHub(),
            const CameraRulesState(
              loading: false,
              rules: DemoHub.cameraRules,
              pending: {3},
            ),
          ),
        ),
      ],
      const CameraRulesView(),
    ),
  );

  screenGolden(
    'camera rules none',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 640),
      providers: [
        BlocProvider<CameraRulesCubit>(
          create: (_) => _Seeded(
            fakeHub(role: HubRole.admin),
            const CameraRulesState(loading: false, rules: CameraRules()),
          ),
        ),
      ],
      const CameraRulesView(),
    ),
  );
}
