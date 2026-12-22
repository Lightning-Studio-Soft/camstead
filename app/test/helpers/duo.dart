import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

/// An iPhone Duo (app/agent-notes/layout.md "The iPhone Duo"): the sizes and
/// the safe area with the strip beside the camera. The closed ones are
/// measured in the running app on iOS 27.1's simulator (2026-12-13,
/// tool/duo_strip); the open ones have the display's real size and a safe
/// area worked out from those, as nothing opens the simulated phone from a
/// script.
enum Duo {
  closed(Size(466, 678), EdgeInsets.only(right: 84, bottom: 34)),
  closedOnSide(Size(678, 466), EdgeInsets.only(right: 84, bottom: 34)),

  /// A case over its left edge, with iOS's "Shift Left Edge" on: the edge as
  /// an inset beside the strip's. Apple says neither how an app is told nor
  /// how wide it is: [caseEdge] is assumed.
  closedInCase(
    Size(466, 678),
    EdgeInsets.only(left: caseEdge, right: 84, bottom: 34),
  ),

  /// The same on its side, that edge up.
  closedInCaseOnSide(
    Size(678, 466),
    EdgeInsets.only(top: caseEdge, right: 84, bottom: 34),
  ),

  /// The same as a narrower window, if that is what iOS does.
  closedShifted(
    Size(466 - caseEdge, 678),
    EdgeInsets.only(right: 84, bottom: 34),
  ),

  /// Turned the other way, the camera on the left.
  closedOnOtherSide(Size(678, 466), EdgeInsets.only(left: 84, bottom: 34)),
  open(Size(669, 951), EdgeInsets.only(top: 24, bottom: 34)),
  openOnSide(Size(951, 669), EdgeInsets.only(right: 84, bottom: 34)),

  /// Half of the open screen, the app on the left: the strip is there.
  halfLeft(Size(470, 669), EdgeInsets.only(left: 84, bottom: 34)),

  /// Not a Duo: any other iPhone on its side, with the notch's room.
  phoneOnSide(Size(874, 402), EdgeInsets.only(left: 62, right: 62, bottom: 21));

  Duo(this.size, this.padding);

  static const double caseEdge = 12;

  final Size size;
  final EdgeInsets padding;

  /// Open and upright there is none.
  bool get strip => padding.left != padding.right;

  SideStripEdge? get edge => !strip
      ? null
      : padding.left > padding.right
      ? SideStripEdge.left
      : SideStripEdge.right;

  /// Where the app may draw.
  Rect get app => Rect.fromLTRB(
    strip ? padding.left : 0,
    0,
    size.width - (strip ? padding.right : 0),
    size.height,
  );
}

/// Puts the app on [duo], as iOS does when the phone is turned, opened or
/// closed: the window changes, then the strip's side is told.
void holdDuo(WidgetTester tester, Duo duo) {
  final p = duo.padding;
  final padding = FakeViewPadding(
    left: p.left * 3,
    top: p.top * 3,
    right: p.right * 3,
    bottom: p.bottom * 3,
  );
  tester.view
    ..devicePixelRatio = 3
    ..physicalSize = duo.size * 3
    ..padding = padding
    ..viewPadding = padding;
  SideStrip.instance
    ..debugSetEdge(duo.edge)
    ..debugSetUnfolded(unfolded: duo.name.startsWith(RegExp('open|half')));
}

/// The titles of what the strip shows: its top button, the page's others
/// and the tabs.
({String? leading, List<String> actions, List<String> tabs, bool blocked})
get strip {
  final shown = SideStrip.instance.debugShown ?? const {};
  String title(Object? item) => (item! as Map)['title'] as String;
  final tabs = shown['tabs'] as Map?;
  return (
    leading: shown['leading'] == null ? null : title(shown['leading']),
    actions: [for (final a in shown['actions'] as List? ?? const []) title(a)],
    tabs: [for (final t in tabs?['items'] as List? ?? const []) title(t)],
    blocked: shown['blocked'] as bool? ?? false,
  );
}

/// Presses the strip's button named [title].
void tapStrip(String title) {
  final shown = SideStrip.instance.debugShown!;
  final items = [?shown['leading'], ...shown['actions']! as List];
  final item = items.cast<Map<Object?, Object?>>().firstWhere(
    (i) => i['title'] == title,
  );
  SideStrip.instance.debugTap(item['id']! as String);
}

Future<void> tapTab(String title) async {
  final tabs = SideStrip.instance.debugShown!['tabs']! as Map;
  final item = (tabs['items'] as List).cast<Map<Object?, Object?>>().firstWhere(
    (i) => i['title'] == title,
  );
  await SideStrip.instance.debugCall(MethodCall('tab', item['id']));
}
