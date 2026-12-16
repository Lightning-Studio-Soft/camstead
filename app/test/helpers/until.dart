import 'package:flutter_test/flutter_test.dart';

/// Waits for [done], however busy the machine is, and fails after 10 s: for
/// work on real timers, where a fixed wait fails at random.
Future<void> until(bool Function() done, {String? reason}) async {
  final waited = Stopwatch()..start();
  while (!done()) {
    if (waited.elapsed > const Duration(seconds: 10)) {
      fail('never came${reason == null ? '' : ': $reason'}');
    }
    await Future<void>.delayed(const Duration(milliseconds: 5));
  }
}
