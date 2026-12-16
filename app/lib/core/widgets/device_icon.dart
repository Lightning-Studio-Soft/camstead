import 'package:camstead/core/design/cs_icons.dart';
import 'package:flutter/widgets.dart';

/// A paired device's or a request's icon by its platform
/// (contracts/hub-api.md: `android`, `ios`, `web`, `desktop`): a computer
/// gets its own since ADR 0109, not Android's.
IconData deviceIcon(String platform) => switch (platform) {
  'ios' => CsIconsFill.appleLogo,
  'desktop' => CsIconsFill.desktop,
  'web' => CsIconsFill.globe,
  _ => CsIconsFill.androidLogo,
};
