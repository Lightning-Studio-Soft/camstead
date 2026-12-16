import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/move_cameras_screen.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/move_cameras_row.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../features/pairing/move_fakes.dart';
import '../helpers/themed.dart';

/// "Move your cameras?" after pairing (ADR 0018): the offer, and after
/// a move the cameras that stayed (one turned off, on a hub before 1.0.3)
/// with the hub's reasons and Try again.
void main() {
  // Neither moves, so no toast (it needs the app's own overlay): Garden
  // with a refused password, C100 turned off.
  setUpAll(
    () => phonePairedWithHome(cameras: const [refusedGarden, movingC100]),
  );
  tearDownAll(GetIt.I.reset);

  Widget paired(ThemeSpec spec, double scale) => phone(
    spec: spec,
    scale: scale,
    providers: [BlocProvider<PairingCubit>(create: (_) => PairedCubit())],
    const PairView(),
  );

  screenGolden('pair move offer', paired, pump: precacheThenPump(8));

  screenGolden(
    'pair move stayed',
    paired,
    pump: (tester) async {
      await precacheThenPump(8)(tester);
      // Every scenario's Move (scrolled to at 2x): one that was tapped
      // waits, with no onPressed, until its move is done.
      final go = find.byWidgetPredicate(
        (w) =>
            w is CsButton &&
            w.key == const Key('pair.moveGo') &&
            w.onPressed != null,
      );
      while (go.evaluate().isNotEmpty) {
        await tester.ensureVisible(go.first);
        await tester.tap(go.first);
        await tester.pump();
      }
      await precacheThenPump(12)(tester);
    },
  );

  // From the hub's settings, any time (2026-12-09): the row, and
  // its screen with the same card.
  screenGolden(
    'move cameras row',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Scaffold(
        // In a list, as in the settings.
        body: ListView(
          padding: const EdgeInsets.all(CsSpace.screen),
          children: const [MoveCamerasRow()],
        ),
      ),
    ),
    pump: precacheThenPump(8),
  );

  screenGolden(
    'move cameras',
    (spec, scale) => phone(spec: spec, scale: scale, const MoveCamerasScreen()),
    pump: precacheThenPump(8),
  );
}
