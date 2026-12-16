import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/presentation/widgets/appearance_widgets.dart';
import 'package:camstead/features/settings/presentation/widgets/theme_preview_card.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Every way to make the app yours. Changes apply app-wide at once (the
/// theme cross-fades) and are remembered.
class AppearanceScreen extends StatelessWidget {
  const AppearanceScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return BlocBuilder<ThemeCubit, ThemeState>(
      builder: (context, s) {
        final cubit = context.read<ThemeCubit>();
        final a = s.appearance;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.settingsAppearance)),
          body: ListView(
            key: const Key('appearance.list'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                CsSpace.s40,
              ),
            ),
            children: [
              AppearancePreview(appearance: a),
              CsSectionHeader(
                title: l.settingsTheme,
                actionLabel: l.settingsSeeAll,
                onAction: () => unawaited(context.push(SettingsPaths.themes)),
              ),
              SizedBox(
                // Large text gives the cards room for a long name.
                height: CsSize.grown(context, CsSize.themeCardHeight),
                child: CsEdgeRow(
                  child: ListView.separated(
                    key: const Key('appearance.themes'),
                    padding: EdgeInsets.zero,
                    scrollDirection: Axis.horizontal,
                    clipBehavior: Clip.none,
                    itemCount: s.available.length + 1,
                    separatorBuilder: (_, _) =>
                        const SizedBox(width: CsSpace.s12),
                    itemBuilder: (context, i) {
                      final auto = i == 0;
                      final spec = auto
                          ? s.autoFor(Brightness.light)
                          : s.available[i - 1];
                      return SizedBox(
                        width: CsSize.grown(context, CsSize.themeCardWidth),
                        child: ThemePreviewCard(
                          key: Key('theme.${auto ? Appearance.auto : spec.id}'),
                          spec: spec,
                          split: auto ? s.autoFor(Brightness.dark) : null,
                          label: auto ? l.settingsThemeAuto : spec.name,
                          selected:
                              s.selectedId ==
                              (auto ? Appearance.auto : spec.id),
                          onTap: () => unawaited(
                            cubit.selectTheme(auto ? Appearance.auto : spec.id),
                          ),
                        ),
                      );
                    },
                  ),
                ),
              ),
              CsSectionHeader(title: l.settingsAccent),
              AccentPicker(
                theme: s.active,
                hue: a.accentHue,
                onChanged: (h) => unawaited(cubit.setAccent(h)),
              ),
              CsSectionHeader(title: l.settingsFont),
              Wrap(
                spacing: CsSpace.s8,
                runSpacing: CsSpace.s8,
                children: [
                  FontPairChip(
                    key: const Key('font.theme'),
                    pair: null,
                    label: l.settingsFontTheme,
                    selected: a.fontPair == null,
                    onTap: () => unawaited(cubit.setFontPair(null)),
                  ),
                  for (final (pair, label) in [
                    ('jakarta-inter', l.settingsFontJakarta),
                    ('inter', l.settingsFontInter),
                    ('manrope', l.settingsFontManrope),
                    ('grotesk', l.settingsFontGrotesk),
                  ])
                    FontPairChip(
                      key: Key('font.$pair'),
                      pair: pair,
                      label: label,
                      selected: a.fontPair == pair,
                      onTap: () => unawaited(cubit.setFontPair(pair)),
                    ),
                ],
              ),
              CsSectionHeader(title: l.settingsTextSize),
              Row(
                children: [
                  Icon(CsIcons.textAa, size: 16, color: t.colors.inkMuted),
                  Expanded(
                    child: Slider(
                      key: const Key('appearance.textSize'),
                      value: a.textScale,
                      min: Appearance.minTextScale,
                      max: Appearance.maxTextScale,
                      divisions: 9,
                      label: l.settingsPercent((a.textScale * 100).round()),
                      onChanged: (v) => unawaited(cubit.setTextScale(v)),
                    ),
                  ),
                  Icon(CsIcons.textAa, size: 26, color: t.colors.inkMuted),
                ],
              ),
              CsSectionHeader(title: l.settingsCorners),
              Wrap(
                spacing: CsSpace.s8,
                runSpacing: CsSpace.s8,
                children: [
                  for (final (c, label) in [
                    (CornerStyle.theme, l.settingsCornersTheme),
                    (CornerStyle.sharp, l.settingsCornersSharp),
                    (CornerStyle.standard, l.settingsCornersStandard),
                    (CornerStyle.round, l.settingsCornersRound),
                  ])
                    CsChip(
                      key: Key('corners.${c.name}'),
                      label: label,
                      selected: a.corners == c,
                      onTap: () => unawaited(cubit.setCorners(c)),
                    ),
                ],
              ),
              CsSectionHeader(title: l.settingsMotion),
              CsSegmented<MotionPref>(
                key: const Key('appearance.motion'),
                selected: a.motion,
                onChanged: (m) => unawaited(cubit.setMotion(m)),
                segments: [
                  CsSegment(
                    value: MotionPref.full,
                    label: l.settingsMotionFull,
                    icon: CsIcons.sparkle,
                  ),
                  CsSegment(
                    value: MotionPref.reduced,
                    label: l.settingsMotionReduced,
                    icon: CsIcons.pause,
                  ),
                ],
              ),
              const SizedBox(height: CsSpace.s12),
              CsGroup(
                children: [
                  CsSwitchRow(
                    key: const Key('appearance.haptics'),
                    icon: CsIconsFill.vibrate,
                    title: l.settingsHaptics,
                    value: a.haptics,
                    onChanged: (v) => unawaited(cubit.setHaptics(on: v)),
                  ),
                ],
              ),
              CsSectionHeader(title: l.settingsGrid),
              CsSegmented<GridLayout>(
                key: const Key('appearance.grid'),
                selected: a.grid,
                onChanged: (g) => unawaited(cubit.setGrid(g)),
                segments: [
                  CsSegment(
                    value: GridLayout.large,
                    label: l.settingsGridLarge,
                    icon: CsIcons.square,
                  ),
                  CsSegment(
                    value: GridLayout.grid,
                    label: l.settingsGridGrid,
                    icon: CsIcons.squaresFour,
                  ),
                  CsSegment(
                    value: GridLayout.list,
                    label: l.settingsGridList,
                    icon: CsIcons.rows,
                  ),
                ],
              ),
              const SizedBox(height: CsSpace.s12),
              CsGroup(
                children: [
                  CsSwitchRow(
                    key: const Key('overlay.name'),
                    icon: CsIconsFill.textAa,
                    title: l.settingsOverlayName,
                    value: a.overlays.name,
                    onChanged: (v) => unawaited(
                      cubit.setOverlays(a.overlays.copyWith(name: v)),
                    ),
                  ),
                  CsSwitchRow(
                    key: const Key('overlay.badges'),
                    icon: CsIconsFill.person,
                    title: l.settingsOverlayBadges,
                    value: a.overlays.badges,
                    onChanged: (v) => unawaited(
                      cubit.setOverlays(a.overlays.copyWith(badges: v)),
                    ),
                  ),
                  CsSwitchRow(
                    key: const Key('overlay.timestamp'),
                    icon: CsIconsFill.clock,
                    title: l.settingsOverlayTime,
                    value: a.overlays.timestamp,
                    onChanged: (v) => unawaited(
                      cubit.setOverlays(a.overlays.copyWith(timestamp: v)),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: CsSpace.s24),
              Center(
                child: CsButton.ghost(
                  key: const Key('appearance.reset'),
                  label: l.settingsReset,
                  icon: CsIcons.arrowCounterClockwise,
                  onPressed: a == const Appearance()
                      ? null
                      : () => unawaited(cubit.reset()),
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}

/// Every bundled theme as a live miniature, Auto first. Tap to apply; hold
/// to peek.
class ThemeGalleryScreen extends StatelessWidget {
  const ThemeGalleryScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<ThemeCubit, ThemeState>(
      builder: (context, s) {
        final cubit = context.read<ThemeCubit>();
        final width = MediaQuery.sizeOf(context).width;
        final columns = (width / 180).floor().clamp(2, 5);
        return Scaffold(
          appBar: CsAppBar(title: Text(l.settingsThemes)),
          body: GridView.builder(
            key: const Key('themes.grid'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                CsSpace.s40,
              ),
            ),
            gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
              crossAxisCount: columns,
              mainAxisSpacing: CsSpace.s16,
              crossAxisSpacing: CsSpace.s16,
              childAspectRatio: 0.72,
            ),
            itemCount: s.available.length + 1,
            itemBuilder: (context, i) {
              final auto = i == 0;
              final spec = auto
                  ? s.autoFor(Brightness.light)
                  : s.available[i - 1];
              final id = auto ? Appearance.auto : spec.id;
              return CsEntrance(
                index: i,
                child: ThemePreviewCard(
                  key: Key('gallery.$id'),
                  spec: spec,
                  split: auto ? s.autoFor(Brightness.dark) : null,
                  label: auto ? l.settingsThemeAuto : spec.name,
                  selected: s.selectedId == id,
                  onTap: () => unawaited(cubit.selectTheme(id)),
                  onLongPressStart: auto
                      ? null
                      : () {
                          CsHaptics.selection();
                          cubit.preview(spec);
                        },
                  onLongPressEnd: auto ? null : cubit.endPreview,
                ),
              );
            },
          ),
        );
      },
    );
  }
}
