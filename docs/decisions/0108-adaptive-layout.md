# Adaptive layout: tablets, foldables and desktop windows

Date: 2026-10-26. Status: accepted 2026-10-27 and built.

## Context

Every screen should work well on phones,
tablets and desktops; the desktop apps follow (ADR 0109). The app had
one breakpoint: a navigation rail from 840 wide, with content centered at
most 720 wide (`CsLayout.inset`, which reads the window's width). Every
other page pushed full-window, so a tablet showed a phone's screens with
wide margins, and live view, a clip and a settings page each covered the
list they came from. There was no hover, no focus ring and no keyboard
shortcut, and full screen forced landscape on every device.

## Decision

1. **Breakpoints** (`CsWindow`, `lib/core/design/cs_layout.dart`, the
   Material ones): compact under 600, medium 600 to 839, expanded 840 to
   1199, large from 1200. Under 480 high a window is "compact height" (a
   phone on its side).
2. **The tabs** (`CsTabsScaffold`, `core/router/shell_scaffold.dart`): a
   bottom bar on compact, a rail from medium (so phones in landscape get
   it), the rail with its labels beside the icons from large. The area
   beside the rail is laid out as if it were the screen
   (`CsLayout.area`: `MediaQuery` narrowed, the rail's side of the safe
   area removed), so `CsLayout.inset` centers there.
3. **List and page** (`CsListDetail`, `core/design/cs_list_detail.dart`):
   two panes from expanded, from large when text is at 2× or more, never
   in a compact-height window.
   - **Where:** Cameras (the list and the picked camera live), History
     (the list and the picked clip's player or event), Settings (the rows
     and a row's first-level page, `features/settings/settings_panes.dart`).
     Deeper pages, Pair a hub and Plus still open full-window.
   - **The pick is a small cubit** (`CsSelection`, `HistoryPick`), not a
     route: the 57 routes stay as they are, and on a narrow window a tap
     pushes today's page (and clears the pick, so a window that widens
     under that page doesn't show the camera twice).
   - **Each pane is its own screen** for layout: `CsLayout.area` narrows
     `MediaQuery` to the pane, so `inset`, grids and rows size from it;
     `CsLayout.window` still reads the whole window (`CsWindowScope`).
   - **A window that narrows under an open page keeps the page**, alone
     and with its state (a `GlobalKey`): a tablet turned to portrait, a
     foldable folded or a Split View drag doesn't stop a live video.
   - **A page in a pane closes into the pick** (`closePage`, `CsPane`):
     live view, the clip player and an event show Close instead of Back;
     deleting a clip there folds it out of the list, and opening a
     trimmed copy opens it in the pane.
   - Pictures don't fly between the list and the pane (`HeroMode` off
     there); they still fly into pushed routes.
4. **Live view in a pane** stops while another tab or a pushed page
   covers it (its `TickerMode`) and starts again when it shows. Its full
   screen is a route over the whole window on the same session (not
   opaque, so the pane under it keeps playing).
5. **Orientation:** full screen turns only a phone (shortest side under
   600) to landscape, and frees the orientation again only where it locked
   it. Embedded live view never locks it. Android 16 ignores an app's
   orientation on screens 600 wide or more anyway; iPad, a multitasking
   app, does too.
6. **Hover and focus:** two derived theme colors (`tool/generate_themes.dart`):
   `hover`, `ink` at 8 % (10 % on dark pages), and `focusRing`, `primary`
   moved until it reaches 3.0 against `bg`, `surface` and `surfaceRaised`
   (three new contrast rules; an accent re-derives it). `CsPressable`,
   under every shared tappable, gives a hand cursor, the tint under a
   pointer, the ring with the keyboard's focus (outside the shape, inside
   for rows in a clipped group) and Enter or Space to tap. Picked items are
   marked: a row tinted, a tile or card ringed in the primary.
7. **Keyboard**, on every platform (tablets have keyboards):
   - ⌘ or Ctrl with 1, 2, 3: Cameras, History, Settings; ⌘ or Ctrl with
     ",": Settings (`AppShortcuts`, over every route);
   - Esc: a sheet, dialog or menu closes itself first; then back from the
     page on top (its `PopScope` decides), else the page in a pane closes;
   - live view (`LiveKeys`): F for full screen and back, Esc out of full
     screen, the arrow keys move a PTZ camera while held (two at once: a
     diagonal) and stop on key-up or when focus leaves;
   - the clip player (`CsPageKeys`): Space plays or pauses, ← and → go
     5 s back or on.
   A page takes the keyboard's focus when it opens; a focused button keeps
   Enter and Space.
8. **Wide goldens:** `wideGolden()` draws one PNG per key screen with
   three windows that cover every theme and both scales (Lagoon 1×
   1180×820, Lagoon Night 2× 820×1180, Sunrise 1× 1440×900). Phone
   goldens stay rule 4's set.

## Consequences

- Phase 3's desktop runners get this layout as it is: a desktop window
  is expanded or large.
- Pairing, its waiting screen and the approve sheet get wide goldens after
  Phase 1 (access requests) merges; it is changing them.
- A settings page in a pane has no Close button: another row, or Esc,
  replaces it. A full-window page's app bar title stays at the window's
  edge while its content is centered.
- `CsLayout.inset` and every grid read `MediaQuery`: anything new laid out
  in a pane must not read the `View`'s size.
- Not verified on an iPad: Split View and Stage Manager (the Simulator
  can't be put in them from a script over SSH). The widths they give are
  covered by the tests and goldens, and on devices by the foldable,
  folded and unfolded, and the tablet in both orientations
  (`docs/qa/2026-10-26-adaptive-layout`).
