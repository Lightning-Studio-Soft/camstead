# 0004 — App design system: themes as data, tokens, motion

Date: 2026-10-04 · Status: accepted

## Context

The app should be fully customizable, with many themes, very simple, with
polished motion, and no violet primary in the default theme. AGENTS.md makes
theming non-negotiable (a widget that ignores the theme is a bug) and asks for
goldens in three themes.

## Decision

- **Themes are data.** `tool/generate_themes.dart` holds 16 palettes (23 color
  roles each, hero gradient, radius scale, font pair) and writes
  `app/assets/themes/<id>.json` + `index.json`, plus compiled-in Dart copies of
  the defaults. It **refuses to write** while any WCAG rule fails (text 4.5:1,
  icons/live dot 3:1) or if a default primary isn't teal. The rules live in
  `contrast_math.dart` (pure Dart), shared by the tool, the runtime fixer and
  the tests, so they can't drift.
- **Defaults:** Lagoon (light, teal `#0B7A72`) and Lagoon Night (dark,
  `#3CC9B9`); "Auto" follows the system between them.
- **One appearance model** (`Appearance`: theme, accent hue, font pair, text
  size 0.85–1.3×, corners, motion, haptics, camera grid layout, tile overlays)
  owned by `ThemeCubit`, persisted as one JSON value. `ThemeEngine.build(spec,
  appearance)` applies overrides, runs the contrast fixer (an accent can never
  make text unreadable) and builds Material 3 `ThemeData` with every
  component themed plus a `CsTokens` extension. Text size and reduce-motion
  are MediaQuery overrides at the app root.
- **Cross-fade:** `CsTokens.lerp` blends every color, radius and text style, so
  `MaterialApp`'s theme animation morphs the whole app on any change.
- **Motion tokens** (`CsMotion`, `SpringCurve`, `CsSprings`): presses
  spring back, thumbs slide on springs, lists stagger with intervals (no
  timers). Reduce motion turns everything into a 150 ms cross-fade.
- **Fonts are bundled** (Inter, Plus Jakarta Sans, Manrope, Space Grotesk; OFL)
  and icons vendored (Phosphor, MIT): no runtime downloads.

## Consequences

- Adding a theme is one entry in the tool and `make themes`; it can't ship
  unreadable. A unit test re-checks every asset and every accent hue.
- Widgets read only `context.cs`; goldens cover Lagoon, Lagoon Night and
  Sunrise at 1× and 2× text. Store or user-made themes later can reuse the
  same JSON shape and fixer.
- Some freedom is traded for safety: a custom accent keeps the theme's
  lightness band and is nudged by the fixer, so it may not match a picked hue
  exactly.
