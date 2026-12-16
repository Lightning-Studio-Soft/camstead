import 'dart:async';
import 'dart:io';

import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:camstead/main.dart' as app;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// The app as it is, for run.sh: it writes down the window, its safe area
/// and the strip's side each time they change, and asks iOS to lie on its
/// side when the test says so (nothing turns a simulated Duo over SSH).
///
/// DUO_DIR (a dart-define; Dart has no environment on iOS) is the tests' out
/// folder on the Mac: `turn` in it says `left` or `right`, the side to lie
/// on, and the measures go to `measured.txt`.
Future<void> main(List<String> args) async {
  const dir = String.fromEnvironment('DUO_DIR');
  final asked = File('$dir/turn');
  final log = File('$dir/measured.txt');
  var before = '';
  // Started first: the app's own main doesn't return for long.
  Timer.periodic(const Duration(milliseconds: 500), (timer) {
    if (timer.tick < 4) return; // the binding is the app's to make
    final turn = switch (asked.existsSync() ? asked.readAsStringSync() : '') {
      'left' => DeviceOrientation.landscapeLeft,
      'right' => DeviceOrientation.landscapeRight,
      _ => null,
    };
    final view = WidgetsBinding.instance.platformDispatcher.views.first;
    final media = MediaQueryData.fromView(view);
    if (turn != null && media.size.width < media.size.height) {
      // Leaving a full screen lets the app turn back: ask again.
      unawaited(SystemChrome.setPreferredOrientations([turn]));
    }
    final now =
        'MEASURED size=${media.size} padding=${media.padding} '
        'viewPadding=${media.viewPadding} edge=${SideStrip.instance.edge} '
        'unfolded=${SideStrip.instance.unfolded} '
        'immersive=${SideStrip.instance.immersive}';
    if (now == before) return;
    before = now;
    log.writeAsStringSync('$now\n', mode: FileMode.append);
  });
  await app.main(args);
}
