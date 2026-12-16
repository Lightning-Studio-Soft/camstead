import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/local_ai/presentation/cubit/camera_ai_cubit.dart';
import 'package:camstead/features/local_ai/presentation/screens/camera_ai_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A hub from before per-camera AI: the route isn't there.
class _OldHub extends FakeHubRepository {
  _OldHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CameraAi>> cameraAi(String cameraId) async =>
      const Err(AppFailure(FailureKind.notFound));
}

/// Camera settings → Hub AI (ADR 0113, 2026-12-05): on until turned off.
void main() {
  blocTest<CameraAiCubit, CameraAiState>(
    'loads on, turns it off and saves',
    build: () => CameraAiCubit(fakeHub(), DemoHub.livingId),
    act: (c) async {
      await c.load();
      await c.set(on: false);
      await c.set(on: false); // no change: no write
    },
    skip: 1,
    expect: () => [
      isA<CameraAiState>()
          .having((s) => s.saving, 'saving', true)
          .having((s) => s.on, 'shows the change', false),
      isA<CameraAiState>()
          .having((s) => s.settings?.on, 'saved', false)
          .having((s) => s.effect, 'effect', CameraAiEffect.saved),
    ],
  );

  blocTest<CameraAiCubit, CameraAiState>(
    'a member can read nothing and change nothing',
    build: () => CameraAiCubit(fakeHub(role: HubRole.member), DemoHub.livingId),
    act: (c) async {
      await c.load();
      await c.set(on: false);
    },
    verify: (c) {
      expect(c.state.settings, isNull);
      expect(c.state.failure?.kind, FailureKind.forbidden);
    },
  );

  blocTest<CameraAiCubit, CameraAiState>(
    'an older hub says to update it',
    build: () => CameraAiCubit(_OldHub(), DemoHub.livingId),
    act: (c) => c.load(),
    verify: (c) => expect(c.state.oldHub, isTrue),
  );

  testWidgets('the switch turns the hub AI off for the camera', (tester) async {
    final hub = fakeHub();
    final cubit = CameraAiCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const CameraAiView())),
    );
    await tester.pump();
    await tester.tap(find.byKey(const Key('cameraAi.on')));
    await tester.pumpAndSettle();
    expect(hub.cameraAis[DemoHub.livingId], isFalse);
  });
}
