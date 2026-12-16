import 'dart:developer' as developer;

import 'package:flutter/foundation.dart';

/// Minimal structured logger. Never log tokens, pairing codes, camera
/// passwords or device keys: everything goes through [Log.redact].
/// `developer.log` alone never reaches logcat or a test's output on a
/// device, so lines are printed too: [d] in debug builds only, [i], [w] and
/// [e] in every build, so a store build on a phone can say what happened
/// (`adb logcat -s flutter`).
abstract final class Log {
  static void _out(
    String tag,
    String message,
    int level, [
    Object? error,
    StackTrace? st,
  ]) {
    final text = redact(message);
    final err = error == null ? null : redact('$error');
    developer.log(text, name: tag, level: level, error: err, stackTrace: st);
    debugPrint('[$tag] $text${err == null ? '' : ' ($err)'}');
  }

  static void d(String tag, String message) {
    if (kDebugMode) _out(tag, message, 500);
  }

  static void i(String tag, String message) => _out(tag, message, 800);

  static void w(String tag, String message, [Object? error]) =>
      _out(tag, message, 900, error);

  static void e(String tag, String message, [Object? error, StackTrace? st]) =>
      _out(tag, message, 1000, error, st);

  static final _secrets = [
    RegExp(r'([a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@]+:)[^@\s/]+(?=@)'),
    RegExp(r'(Bearer\s+)[A-Za-z0-9_\-\.=]+'),
    RegExp(
      r'((?:token|password|passwd|pass|pwd|loginpas|secret|seed|code|key)["=:\s]+)[^&\s",}]+',
      caseSensitive: false,
    ),
    RegExp(r'([?&]c=)[^&\s"]+'),
    RegExp(r'(camstead\.bearer\.)[A-Za-z0-9_\-]+'),
  ];

  /// [text] with bearer tokens, `token=`/`password=`/`c=` values and the
  /// WebSocket bearer subprotocol replaced by `***`.
  static String redact(String text) {
    var out = text;
    for (final re in _secrets) {
      out = out.replaceAllMapped(re, (m) => '${m[1]}***');
    }
    return out;
  }
}
