import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/move_cameras_screen.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/move_cameras_row.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/themed.dart';
import 'move_fakes.dart';
import 'pair_screen_test.dart' show frames, phoneView;

/// "Move your cameras?" after pairing (ADR 0018). Before 2026-12-09 a
/// camera that couldn't move left the same card and a toast.
void main() {
  late Map<String, MovingHub> hubs;
  setUp(() async => hubs = await phonePairedWithHome());
  tearDown(GetIt.I.reset);

  Future<void> paired(WidgetTester tester) async {
    phoneView(tester);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<PairingCubit>(
          create: (_) => PairedCubit(),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
  }

  Future<void> tapAndSettle(WidgetTester tester, String key) async {
    await tester.ensureVisible(find.byKey(Key(key)));
    await tester.tap(find.byKey(Key(key)));
    await frames(tester);
    // The "moved" toast goes away.
    await tester.pump(const Duration(seconds: 8));
    await frames(tester);
  }

  testWidgets('a camera that stayed shows why, with Try again', (tester) async {
    await paired(tester);
    expect(find.byKey(const Key('pair.move')), findsOneWidget);
    await tapAndSettle(tester, 'pair.moveGo');

    expect(find.byKey(const Key('pair.move')), findsNothing);
    expect(find.byKey(const Key('pair.moveStayed')), findsOneWidget);
    expect(find.text('1 camera stayed'), findsOneWidget);
    expect(find.text('It still works on this phone.'), findsOneWidget);
    expect(find.text('C100'), findsOneWidget);
    expect(find.text('Camera is offline'), findsOneWidget);
    // Garden moved and left the phone: on one hub only.
    expect(hubs['phone-hub']!.removed, ['garden-on-phone']);
    expect(find.byKey(const Key('pair.moveRetry')), findsOneWidget);
    expect(find.byKey(const Key('pair.open')), findsOneWidget);

    // Still off: it stays, and Garden isn't added twice.
    await tapAndSettle(tester, 'pair.moveRetry');
    expect(find.text('1 camera stayed'), findsOneWidget);
    expect(hubs['home-hub']!.added.map((a) => a.name), [
      'Garden',
      'C100',
      'Garden',
      'C100',
    ]);
  });

  testWidgets('settings offer Move cameras while any are still on this phone', (
    tester,
  ) async {
    (GetIt.I<PhoneHub>() as FakePhoneHub).cameras = const [movingGarden];
    phoneView(tester);
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const Scaffold(body: MoveCamerasRow()),
        ),
        GoRoute(
          path: SettingsPaths.moveCameras,
          builder: (_, _) => const MoveCamerasScreen(),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await frames(tester);
    expect(find.text('1 camera still on this phone'), findsOneWidget);

    await tester.tap(find.byKey(const Key('hub.moveCameras')));
    await frames(tester);
    expect(find.text('Move cameras'), findsOneWidget);
    expect(find.byKey(const Key('pair.move')), findsOneWidget);

    // Every camera moved: back to the settings, which offer nothing.
    await tapAndSettle(tester, 'pair.moveGo');
    expect(find.byType(MoveCamerasScreen), findsNothing);
    expect(find.byKey(const Key('hub.moveCameras')), findsNothing);
    expect(hubs['home-hub']!.added.map((a) => a.name), ['Garden']);
  });
}
