import 'package:clock/clock.dart';

/// The app-wide clock. Domain code takes a [Clock] (this one's [clock]);
/// never `DateTime.now()`. Tests pass a fixed clock.
class AppClock {
  AppClock([Clock? clock]) : clock = clock ?? const Clock();

  final Clock clock;

  DateTime now() => clock.now();
}
