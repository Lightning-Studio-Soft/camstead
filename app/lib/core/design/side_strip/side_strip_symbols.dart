import 'package:camstead/core/design/cs_icons.dart';
import 'package:flutter/widgets.dart';

/// iOS's own drawing (SF Symbols) of the icons the app's bars use, for the
/// buttons beside an iPhone Duo's camera. An icon that isn't here is sent as
/// a picture of itself (side_strip.dart), so a new button always shows; add
/// it here so that it looks like its neighbors.
/// `tool/duo_strip` checks that iOS has every name.
final Map<IconData, String> sideStripSymbols = {
  CsIcons.arrowLeft: 'chevron.backward',
  CsIcons.x: 'xmark',
  CsIcons.check: 'checkmark',
  // The tabs.
  CsIcons.videoCamera: 'video',
  CsIconsFill.videoCamera: 'video.fill',
  CsIcons.clockCounterClockwise: 'clock.arrow.circlepath',
  CsIconsFill.clockCounterClockwise: 'clock.arrow.circlepath',
  CsIcons.gear: 'gearshape',
  CsIconsFill.gear: 'gearshape.fill',
  // The pages' actions.
  CsIconsBold.plus: 'plus',
  CsIcons.plus: 'plus',
  CsIconsBold.squaresFour: 'square.grid.2x2',
  CsIcons.slidersHorizontal: 'slider.horizontal.3',
  CsIcons.arrowClockwise: 'arrow.clockwise',
  CsIcons.info: 'info.circle',
  CsIcons.bell: 'bell',
  CsIcons.bellSlash: 'bell.slash',
  CsIcons.dotsThree: 'ellipsis',
  CsIcons.dotsThreeVertical: 'ellipsis',
  CsIcons.trash: 'trash',
  CsIcons.shareNetwork: 'square.and.arrow.up',
  CsIcons.pencilSimple: 'pencil',
};
