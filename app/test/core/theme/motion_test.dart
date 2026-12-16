import 'package:camstead/core/theme/motion.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('a spring starts at 0 and ends exactly on 1', () {
    for (final s in [
      CsSprings.press,
      CsSprings.thumb,
      CsSprings.pop,
      CsSprings.settle,
    ]) {
      expect(s.transform(0), 0);
      expect(s.transform(1), 1);
      expect(s.duration, greaterThan(Duration.zero));
    }
  });

  test(
    'an underdamped spring overshoots a little; a critical one never does',
    () {
      final bouncy = SpringCurve(stiffness: 300, dampingRatio: 0.6);
      final samples = [
        for (var i = 0; i <= 100; i++) bouncy.transform(i / 100),
      ];
      expect(samples.reduce((a, b) => a > b ? a : b), greaterThan(1.0));
      expect(samples.reduce((a, b) => a > b ? a : b), lessThan(1.2));
      final calm = SpringCurve(stiffness: 300, dampingRatio: 1);
      for (var i = 0; i <= 100; i++) {
        expect(calm.transform(i / 100), lessThanOrEqualTo(1.0 + 1e-9));
      }
    },
  );

  test('stiffer springs settle sooner', () {
    expect(
      SpringCurve(stiffness: 500, dampingRatio: 0.8).duration,
      lessThan(SpringCurve(stiffness: 100, dampingRatio: 0.8).duration),
    );
  });
}
