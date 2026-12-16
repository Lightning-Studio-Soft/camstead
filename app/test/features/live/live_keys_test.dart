import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/widgets/live_keys.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// Records the joystick calls the keys make.
class _Ptz extends LiveCubit {
  _Ptz(HubRepository hub, Camera camera)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: camera.id,
      ) {
    emit(LiveState(cameraId: camera.id, camera: camera));
  }

  final calls = <PtzDirection?>[];

  @override
  void ptzPress(PtzDirection direction) => calls.add(direction);

  @override
  void ptzRelease() => calls.add(null);
}

/// Live view's keys (ADR 0108): arrows move a PTZ camera while held, F
/// goes full screen, Esc leaves it.
void main() {
  final cameras = DemoHub.cameras(testNow);
  final ptzCamera = cameras.firstWhere((c) => c.id == DemoHub.livingId);

  Future<(_Ptz, List<String>)> pump(
    WidgetTester tester, {
    Camera? camera,
    bool fullscreen = false,
  }) async {
    final cubit = _Ptz(fakeHub(), camera ?? ptzCamera);
    addTearDown(cubit.close);
    final full = <String>[];
    await tester.pumpWidget(
      themedApp(
        BlocProvider<LiveCubit>.value(
          value: cubit,
          child: LiveKeys(
            fullscreen: fullscreen,
            onFullscreen: () => full.add('toggle'),
            child: const Scaffold(body: Text('live')),
          ),
        ),
      ),
    );
    // It takes the keyboard's focus after its first frame.
    await tester.pump();
    return (cubit, full);
  }

  testWidgets('an arrow moves while held and stops when let go', (
    tester,
  ) async {
    final (cubit, _) = await pump(tester);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.arrowLeft);
    await tester.sendKeyRepeatEvent(LogicalKeyboardKey.arrowLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.arrowLeft);
    expect(cubit.calls, [PtzDirection.left, null]);
  });

  testWidgets('two arrows make a diagonal, one let go keeps the other', (
    tester,
  ) async {
    final (cubit, _) = await pump(tester);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.arrowUp);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.arrowRight);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.arrowUp);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.arrowRight);
    expect(cubit.calls, [
      PtzDirection.up,
      PtzDirection.rightUp,
      PtzDirection.right,
      null,
    ]);
  });

  testWidgets('a camera that does not move leaves the arrows alone', (
    tester,
  ) async {
    final still = cameras.firstWhere((c) => !c.capabilities.canMove);
    final (cubit, _) = await pump(tester, camera: still);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
    expect(cubit.calls, isEmpty);
  });

  testWidgets('F goes full screen, Esc leaves it', (tester) async {
    final (_, full) = await pump(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyF);
    // Esc out of full screen only.
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    expect(full, ['toggle']);
    final (_, inFull) = await pump(tester, fullscreen: true);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    expect(inFull, ['toggle']);
  });
}
