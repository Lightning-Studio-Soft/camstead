import 'package:flutter_timezone/flutter_timezone.dart';

/// The phone's IANA time zone. Schedules run in the hub's time zone, which
/// the owner sets from their phone.
class LocalTimeZone {
  /// [fixed] replaces the platform's answer (tests).
  const LocalTimeZone([this.fixed]);

  final String? fixed;

  Future<String> name() async {
    if (fixed case final name?) return name;
    try {
      return (await FlutterTimezone.getLocalTimezone()).identifier;
    } on Object {
      return 'UTC';
    }
  }
}
