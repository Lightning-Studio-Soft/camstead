import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/features/live/presentation/widgets/ptz_joystick.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

void main() {
  const r = 100.0;
  test('8 directions in screen coordinates (y down)', () {
    expect(directionFor(const Offset(80, 0), r), PtzDirection.right);
    expect(directionFor(const Offset(-80, 0), r), PtzDirection.left);
    expect(directionFor(const Offset(0, -80), r), PtzDirection.up);
    expect(directionFor(const Offset(0, 80), r), PtzDirection.down);
    expect(directionFor(const Offset(60, -60), r), PtzDirection.rightUp);
    expect(directionFor(const Offset(-60, -60), r), PtzDirection.leftUp);
    expect(directionFor(const Offset(-60, 60), r), PtzDirection.leftDown);
    expect(directionFor(const Offset(60, 60), r), PtzDirection.rightDown);
  });

  test('a dead zone in the middle', () {
    expect(directionFor(const Offset(10, 10), r), isNull);
  });

  test('pan-only cameras get left/right only; tilt-only up/down', () {
    expect(
      directionFor(const Offset(60, -70), r, tilt: false),
      PtzDirection.right,
    );
    expect(
      directionFor(const Offset(-60, -70), r, pan: false),
      PtzDirection.up,
    );
    expect(directionFor(const Offset(0, -80), r, tilt: false), isNull);
  });

  testWidgets('a joystick removed while held reports the release', (
    tester,
  ) async {
    final seen = <PtzDirection?>[];
    final shown = ValueNotifier(true);
    await tester.pumpWidget(
      themedApp(
        Center(
          child: ValueListenableBuilder(
            valueListenable: shown,
            builder: (_, on, _) => on
                ? PtzJoystick(onDirection: seen.add, semanticsLabel: 'PTZ')
                : const SizedBox.shrink(),
          ),
        ),
      ),
    );
    final center = tester.getCenter(find.byType(PtzJoystick));
    final g = await tester.startGesture(center);
    await g.moveBy(const Offset(60, 0));
    await tester.pump();
    expect(seen, [PtzDirection.right]);
    // Gone mid-hold (rotation, fullscreen): never left turning.
    shown.value = false;
    await tester.pump();
    expect(seen, [PtzDirection.right, null]);
    await g.up();
  });

  testWidgets('in a scroll view, the first move past the slop turns it', (
    tester,
  ) async {
    final seen = <PtzDirection?>[];
    await tester.pumpWidget(
      themedApp(
        ListView(
          children: [
            const SizedBox(height: 100),
            Center(
              child: PtzJoystick(onDirection: seen.add, semanticsLabel: 'PTZ'),
            ),
            const SizedBox(height: 2000),
          ],
        ),
      ),
    );
    final center = tester.getCenter(find.byType(PtzJoystick));
    final g = await tester.startGesture(center);
    await g.moveTo(center + const Offset(-60, 0)); // one jump, as a flick
    await tester.pump();
    expect(seen, [PtzDirection.left]);
    await g.up();
    await tester.pump();
    expect(seen, [PtzDirection.left, null]);
  });

  testWidgets('holding the joystick never scrolls the page', (tester) async {
    final seen = <PtzDirection?>[];
    final scroll = ScrollController();
    addTearDown(scroll.dispose);
    await tester.pumpWidget(
      themedApp(
        ListView(
          controller: scroll,
          children: [
            const SizedBox(height: 100),
            Center(
              child: PtzJoystick(onDirection: seen.add, semanticsLabel: 'PTZ'),
            ),
            const SizedBox(height: 2000),
          ],
        ),
      ),
    );
    final center = tester.getCenter(find.byType(PtzJoystick));
    // Tilting is a vertical drag, the same as scrolling: in small steps,
    // as a thumb moves.
    final g = await tester.startGesture(center);
    for (var i = 0; i < 12; i++) {
      await g.moveBy(const Offset(0, -6));
      await tester.pump();
    }
    expect(scroll.offset, 0, reason: 'the page stayed put');
    expect(seen.last, PtzDirection.up);
    for (var i = 0; i < 24; i++) {
      await g.moveBy(const Offset(0, 6));
      await tester.pump();
    }
    expect(scroll.offset, 0);
    expect(seen.last, PtzDirection.down);
    await g.up();
    await tester.pump();
    expect(seen.last, isNull);
    // Elsewhere on the page, a drag still scrolls.
    await tester.drag(find.byType(ListView), const Offset(0, -300));
    await tester.pump();
    expect(scroll.offset, greaterThan(0));
  });
}
