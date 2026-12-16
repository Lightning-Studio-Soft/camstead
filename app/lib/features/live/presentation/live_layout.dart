import 'dart:math' as math;

import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/painting.dart';

/// Where live view's controls go (ADR 0108): under the video on a phone
/// and in a narrow area, in a column beside it once the area leaves the
/// video at least [minVideo] wide next to the column.
abstract final class LiveLayout {
  /// The controls' column beside the video.
  static const double controls = 300;

  /// The same at 2× text or more, where the buttons' words need room.
  static const double controlsBigText = 380;

  /// The narrowest video beside the column; under it the controls go
  /// under the video.
  static const double minVideo = 440;

  /// Padding around and between the two columns.
  static const double gaps = CsSpace.s12 * 2 + CsSpace.s20;

  /// The controls column's width in an area [width] wide, or null when
  /// they go under the video.
  static double? sideColumn(double width, {required bool bigText}) {
    final column = bigText ? controlsBigText : controls;
    return width >= column + minVideo + gaps ? column : null;
  }

  /// In a window under `CsLayout.compactHeight` (a phone on its side): the
  /// column with the camera's name and controls beside the video, in an
  /// area [width] wide between the safe area's sides. Null when the video
  /// would come out under [shortMinVideo] wide: it has the width then.
  static double? shortColumn(double width) =>
      width >= shortControls + shortMinVideo + CsSpace.s12
      ? shortControls
      : null;

  /// Without that column: the tallest video that is whole on the screen
  /// under the camera's name.
  static double shortVideo(double height, EdgeInsets padding) =>
      height - padding.top - shortTopBar - CsSpace.s16;

  static const double shortTopBar = 56;
  static const double shortControls = 288;
  static const double shortMinVideo = 420;

  /// How far a full-screen video's buttons stay from its edges so that none
  /// is under the camera: what the safe area ([padding]) takes past the
  /// black beside and above a video of [aspect] centered in [screen].
  static EdgeInsets clearOfCamera(
    Size screen,
    EdgeInsets padding,
    double aspect,
  ) {
    final width = math.min(screen.width, screen.height * aspect);
    final side = (screen.width - width) / 2;
    final above = (screen.height - width / aspect) / 2;
    return EdgeInsets.fromLTRB(
      math.max(0, padding.left - side),
      math.max(0, padding.top - above),
      math.max(0, padding.right - side),
      0,
    );
  }
}
