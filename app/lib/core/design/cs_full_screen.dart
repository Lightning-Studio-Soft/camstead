import 'dart:async';

import 'package:camstead/core/design/cs_layout.dart';
import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// The system's side of a video on the full screen (live view, a clip): its
/// bars hide, and a phone turns to landscape. A tablet or a window keeps how
/// it was held (ADR 0108), and so does an iPhone Duo held open, whose halves
/// are a phone's width; one opened during the full screen is let go (ADR
/// 0122). The video itself goes in a [SideStripImmersive].
class CsFullScreen {
  bool _on = false;

  /// [enter] turned a phone to landscape: [leave] lets it turn again.
  bool _turned = false;

  /// [turn]: false for a video beside a list, whose window is wide enough.
  Future<void> enter(BuildContext context, {bool turn = true}) async {
    if (_on) return;
    _on = true;
    final strip = SideStrip.instance;
    _turned =
        turn &&
        CsLayout.windowSize(context).shortestSide < CsLayout.medium &&
        !strip.unfolded;
    strip.addListener(_unfolded);
    await SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    if (_turned) {
      await SystemChrome.setPreferredOrientations(const [
        DeviceOrientation.landscapeLeft,
        DeviceOrientation.landscapeRight,
      ]);
    }
  }

  Future<void> leave() async {
    if (!_on) return;
    _on = false;
    SideStrip.instance.removeListener(_unfolded);
    final turned = _turned;
    _turned = false;
    await SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    if (turned) await SystemChrome.setPreferredOrientations(const []);
  }

  void _unfolded() {
    if (!_turned || !SideStrip.instance.unfolded) return;
    _turned = false;
    unawaited(SystemChrome.setPreferredOrientations(const []));
  }
}
