import 'package:camstead/features/live/presentation/live_layout.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('controls under the video on phones, tablets and a narrow pane', () {
    for (final width in <double>[390, 660, 700, 740]) {
      expect(LiveLayout.sideColumn(width, bigText: false), isNull);
    }
  });

  test('beside it in a wide pane or page', () {
    // The pane beside the list on a 1440 wide desktop, a page on it.
    expect(LiveLayout.sideColumn(820, bigText: false), LiveLayout.controls);
    expect(LiveLayout.sideColumn(1220, bigText: false), LiveLayout.controls);
  });

  test('2× text needs a wider column, so more room', () {
    expect(LiveLayout.sideColumn(820, bigText: true), isNull);
    expect(
      LiveLayout.sideColumn(1220, bigText: true),
      LiveLayout.controlsBigText,
    );
  });
}
