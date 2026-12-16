import 'package:camstead/features/history/presentation/widgets/clip_controls.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('every action in one row when their widths fit', () {
    expect(ClipActionsBar.rows(6, 350, 54), (6, 1));
  });

  test('wraps into even rows rather than cutting labels', () {
    // Six actions that need 130 each in a 680 wide pane: 3 and 3, not 5
    // and 1.
    expect(ClipActionsBar.rows(6, 680, 130), (3, 2));
    expect(ClipActionsBar.rows(5, 300, 130), (2, 3));
  });

  test('one per row at worst', () {
    expect(ClipActionsBar.rows(3, 80, 130), (1, 3));
  });
}
