# The iPhone Duo: iOS's own buttons beside the camera

Date: 2026-12-13. Status: accepted (2026-12-13: support the iPhone Duo
upright and on its side, with Apple's own glass buttons beside the camera).
Adds to ADR 0108 (adaptive layouts).

## Context

Closed, the iPhone Duo is 466×678 points, wider and shorter than any other
iPhone, and the same turned (678×466). Open it is 669×951, or 951×669 on its
side. Apart from open and upright, the camera and the status bar sit at the
side, in a strip 84 points wide, and iOS expects an app's navigation bar and
tab bar to be in that strip too.

iOS only lays bars out down the strip for its own `UINavigationController` and
`UITabBarController`. Flutter draws its own bars, and no plugin or Flutter
release does this.

## Decision

- **iOS draws the strip, Flutter says what is in it.**
  `ios/Runner/SideStrip.swift` lays an empty navigation controller and tab bar
  controller over Flutter's view, and lets touches outside their buttons
  through. `lib/core/design/side_strip/` reads what is on the screen once a
  frame (the top page's Back or Close, its icon buttons and menus, the tabs)
  and sends it over the channel `camstead/side_strip`. The buttons are real
  Liquid Glass, with iOS's sizes, menus and accessibility.
- **The edge decides, not the model.** iOS names the strip's side
  (`verticalBarEdge`, iOS 27.1). With none, on every other device and on the
  Duo open and upright, nothing is made and the app is as before.
- **The app is laid out beside the strip** (`SideStripFrame`), so no screen
  has to know about it. The page's colour, and a header's wash
  (`SideStripWash`), go on under the strip: one surface, no edge.
- **What covers the page blocks the strip.** iOS's buttons lie over
  everything Flutter draws. So they act only while a finger could reach the
  page: under a sheet, dialog or menu they are dimmed and do nothing, under
  App lock the strip is empty.
- **Full screen takes the whole display** (live view, and now a clip), with no
  strip and our own buttons kept clear of the camera. A closed phone turns to
  landscape. One held open doesn't, as its halves are a phone's width, and one
  opened during full screen is let go. "Open" is the hinge's word, never the
  window's size.
- **A short window has its own layout** (under 480 points high: the Duo closed
  and on its side, any iPhone on its side). Live view, the clip player and an
  event put the picture beside its controls. Where there's no room for both
  (the Duo, 594 points beside the strip) the whole picture comes first and the
  rest scrolls. Page padding (`CsLayout.inset`) keeps clear of the camera at
  the side of every iPhone.
- **A page left alone by a narrowed window has a Close.** ADR 0108 gives a
  settings page in a pane none, as another row replaces it. Folding the phone
  or turning a tablet leaves that page without its list, and it had no way
  back.

## Alternatives

- **Draw look-alike buttons in Flutter:** they wouldn't be Liquid Glass, and
  they'd drift from iOS with each release.
- **Only keep clear of the strip:** safe, but 84 empty points, and bars on top
  of a screen that is already short.
- **Rebuild the app's navigation in UIKit:** the tabs and pages are shared
  with Android and desktop.

## Consequences

- Every page uses `CsAppBar`, not `AppBar`
  (`test/core/design/side_strip/app_bars_test.dart` fails otherwise), and a
  page with its own header wraps its buttons in `SideStripButtons`.
- An icon used in a bar needs its SF Symbol in `side_strip_symbols.dart`.
  Without one it is sent as a picture.
- Building needs Xcode 27.1 or later for the iOS 27.1 API. Older iOS versions
  run the same app without the strip.
- **Not tried on a real iPhone Duo, nor opened on the simulator:** nothing
  opens the simulated phone from a script. The closed sizes are measured in
  the running app. The open ones have the display's size and a safe area
  worked out from the closed ones.
- **flutter/flutter#195401** (a black screen when an app starts cold on the
  open Duo) happens when a Flutter engine is made before the window. Ours is
  made with the scene's storyboard, and plugins are registered in
  `didInitializeImplicitFlutterEngine`, the arrangement reported there as
  working on the phone, so there is no workaround in the Runner. This can't be
  proven without the hardware.

## Amendment 2026-12-22: a case over the left edge

iOS has a setting for cases that cover the closed phone's left edge ("Shift
Left Edge"). Apple documents it for people only: not how an app is told, nor by
how many points, and the Simulator hasn't got it.

- **Every way iOS could say it ends as safe area.** A narrower window or a
  deeper safe area needs nothing. A region iOS 27.1 calls occluded along a
  whole side, which Flutter doesn't read, becomes safe area in
  `SideStrip.swift` (`CoveredSides`): the deeper of the two, never their sum.
- **The page moves, its background doesn't.** Pages keep their margin from the
  covered edge, and their colour goes on under the case.
- **Only a thin edge counts** (40 points at most), so nothing else iOS may call
  occluded moves the app.
- Not seen on a real iPhone Duo with the setting on. The Simulator is told of a
  covered edge (`CASE_EDGE` in `app/tool/duo_strip/run.sh`), 12 points wide by
  guess.
