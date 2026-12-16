import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/contrast.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/desktop_page_transitions.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:flutter/cupertino.dart' show CupertinoPageTransitionsBuilder;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Maps a [ThemeSpec] plus the user's [Appearance] to Material 3
/// [ThemeData] with every component themed and the [CsTokens] extension.
/// The contrast fixer always runs, so no combination ships unreadable text.
abstract final class ThemeEngine {
  static ThemeData build(
    ThemeSpec input, [
    Appearance appearance = const Appearance(),
  ]) {
    final spec = applyAppearance(input, appearance);
    final t = CsTokens.fromSpec(spec);
    final c = spec.colors;
    final scheme = ColorScheme(
      brightness: spec.brightness,
      primary: c.primary,
      onPrimary: c.onPrimary,
      primaryContainer: c.primaryContainer,
      onPrimaryContainer: c.onPrimaryContainer,
      secondary: c.primary,
      onSecondary: c.onPrimary,
      secondaryContainer: c.primaryContainer,
      onSecondaryContainer: c.onPrimaryContainer,
      tertiary: c.person,
      onTertiary: c.onBadge,
      error: c.danger,
      onError: c.onDanger,
      surface: c.bg,
      onSurface: c.ink,
      onSurfaceVariant: c.inkMuted,
      surfaceContainerLowest: c.surfaceRaised,
      surfaceContainerLow: c.surfaceRaised,
      surfaceContainer: c.surface,
      surfaceContainerHigh: c.surface,
      surfaceContainerHighest: c.surface,
      outline: c.line,
      outlineVariant: c.line,
      shadow: c.shadowTint,
      scrim: c.scrim,
    );
    final textTheme = TextTheme(
      displayLarge: t.text.display,
      displayMedium: t.text.display.copyWith(fontSize: 30),
      displaySmall: t.text.display.copyWith(fontSize: 26),
      headlineLarge: t.text.title,
      headlineMedium: t.text.title.copyWith(fontSize: 22),
      headlineSmall: t.text.headline.copyWith(fontSize: 20),
      titleLarge: t.text.title,
      titleMedium: t.text.headline,
      titleSmall: t.text.label,
      bodyLarge: t.text.body,
      bodyMedium: t.text.body.copyWith(fontSize: 15),
      bodySmall: t.text.caption,
      labelLarge: t.text.label,
      labelMedium: t.text.label.copyWith(fontSize: 13),
      labelSmall: t.text.caption,
    );
    final overlay =
        (spec.isDark ? SystemUiOverlayStyle.light : SystemUiOverlayStyle.dark)
            .copyWith(
              statusBarColor: Colors.transparent,
              systemNavigationBarColor: c.surfaceRaised,
            );
    return ThemeData(
      useMaterial3: true,
      brightness: spec.brightness,
      colorScheme: scheme,
      scaffoldBackgroundColor: c.bg,
      canvasColor: c.bg,
      fontFamily: fontPairs[spec.fontPair]?.body ?? 'Inter',
      textTheme: textTheme,
      extensions: [t],
      splashFactory: InkSparkle.splashFactory,
      dividerTheme: DividerThemeData(color: c.line, thickness: 1, space: 1),
      iconTheme: IconThemeData(color: c.ink, size: 22),
      appBarTheme: AppBarTheme(
        backgroundColor: c.bg,
        foregroundColor: c.ink,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
        scrolledUnderElevation: 0,
        centerTitle: false,
        titleTextStyle: t.text.headline,
        systemOverlayStyle: overlay,
      ),
      navigationBarTheme: NavigationBarThemeData(
        backgroundColor: c.surfaceRaised,
        surfaceTintColor: Colors.transparent,
        indicatorColor: c.primaryContainer,
        indicatorShape: RoundedRectangleBorder(borderRadius: t.radii.pillBr),
        elevation: 0,
        height: 68,
        labelTextStyle: WidgetStateProperty.resolveWith(
          (s) => t.text.caption.copyWith(
            color: s.contains(WidgetState.selected)
                ? c.onPrimaryContainer
                : c.inkMuted,
            fontWeight: s.contains(WidgetState.selected)
                ? FontWeight.w700
                : FontWeight.w500,
          ),
        ),
        iconTheme: WidgetStateProperty.resolveWith(
          (s) => IconThemeData(
            size: 24,
            color: s.contains(WidgetState.selected)
                ? c.onPrimaryContainer
                : c.inkMuted,
          ),
        ),
      ),
      navigationRailTheme: NavigationRailThemeData(
        backgroundColor: c.surfaceRaised,
        indicatorColor: c.primaryContainer,
        elevation: 0,
        labelType: NavigationRailLabelType.all,
        groupAlignment: -1,
        selectedLabelTextStyle: t.text.caption.copyWith(
          color: c.onPrimaryContainer,
          fontWeight: FontWeight.w700,
        ),
        unselectedLabelTextStyle: t.text.caption.copyWith(
          color: c.inkMuted,
          fontWeight: FontWeight.w500,
        ),
        selectedIconTheme: IconThemeData(size: 24, color: c.onPrimaryContainer),
        unselectedIconTheme: IconThemeData(size: 24, color: c.inkMuted),
      ),
      bottomSheetTheme: BottomSheetThemeData(
        backgroundColor: c.surfaceRaised,
        surfaceTintColor: Colors.transparent,
        showDragHandle: true,
        dragHandleColor: c.line,
        modalBarrierColor: c.scrim.withValues(alpha: 0.45),
        shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
      ),
      dialogTheme: DialogThemeData(
        backgroundColor: c.surfaceRaised,
        surfaceTintColor: Colors.transparent,
        shape: RoundedRectangleBorder(borderRadius: t.radii.cardBr),
        titleTextStyle: t.text.headline,
        contentTextStyle: t.text.body,
      ),
      inputDecorationTheme: InputDecorationTheme(
        filled: true,
        fillColor: c.surface,
        hintStyle: t.text.body.copyWith(color: c.inkMuted),
        labelStyle: t.text.body.copyWith(color: c.inkMuted),
        floatingLabelStyle: t.text.label.copyWith(color: c.primary),
        contentPadding: const EdgeInsets.symmetric(
          horizontal: 16,
          vertical: 14,
        ),
        border: OutlineInputBorder(
          borderRadius: t.radii.buttonBr,
          borderSide: BorderSide.none,
        ),
        enabledBorder: OutlineInputBorder(
          borderRadius: t.radii.buttonBr,
          borderSide: BorderSide.none,
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: t.radii.buttonBr,
          borderSide: BorderSide(color: c.primary, width: 1.5),
        ),
        errorBorder: OutlineInputBorder(
          borderRadius: t.radii.buttonBr,
          borderSide: BorderSide(color: c.danger, width: 1.5),
        ),
        errorStyle: t.text.caption.copyWith(color: c.danger),
      ),
      textSelectionTheme: TextSelectionThemeData(
        cursorColor: c.primary,
        selectionColor: c.primary.withValues(alpha: 0.3),
        selectionHandleColor: c.primary,
      ),
      progressIndicatorTheme: ProgressIndicatorThemeData(
        color: c.primary,
        linearTrackColor: c.primaryContainer,
        circularTrackColor: c.primaryContainer,
      ),
      switchTheme: SwitchThemeData(
        thumbColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.selected) ? c.onPrimary : c.inkMuted,
        ),
        trackColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.selected) ? c.primary : c.surface,
        ),
        trackOutlineColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.selected) ? c.primary : c.line,
        ),
      ),
      sliderTheme: SliderThemeData(
        activeTrackColor: c.primary,
        inactiveTrackColor: c.primaryContainer,
        thumbColor: c.primary,
        overlayColor: c.primary.withValues(alpha: 0.12),
        valueIndicatorColor: c.primary,
        valueIndicatorTextStyle: t.text.label.copyWith(color: c.onPrimary),
      ),
      tooltipTheme: TooltipThemeData(
        decoration: BoxDecoration(color: c.ink, borderRadius: t.radii.chipBr),
        textStyle: t.text.caption.copyWith(color: c.bg),
      ),
      listTileTheme: ListTileThemeData(
        iconColor: c.inkMuted,
        textColor: c.ink,
        titleTextStyle: t.text.body,
        subtitleTextStyle: t.text.caption,
      ),
      iconButtonTheme: IconButtonThemeData(
        style: IconButton.styleFrom(
          foregroundColor: c.ink,
          minimumSize: const Size(48, 48),
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: TextButton.styleFrom(
          foregroundColor: c.primary,
          textStyle: t.text.label,
          shape: RoundedRectangleBorder(borderRadius: t.radii.buttonBr),
        ),
      ),
      pageTransitionsTheme: const PageTransitionsTheme(
        builders: {
          TargetPlatform.android: FadeForwardsPageTransitionsBuilder(),
          TargetPlatform.iOS: CupertinoPageTransitionsBuilder(),
          // Computers (ADR 0109): a short fade, not a phone's slide.
          TargetPlatform.macOS: CsDesktopPageTransitionsBuilder(),
          TargetPlatform.windows: CsDesktopPageTransitionsBuilder(),
          TargetPlatform.linux: CsDesktopPageTransitionsBuilder(),
        },
      ),
      // A mouse needs a scrollbar it can see and grab; touch keeps the
      // platform's thin, fading one.
      scrollbarTheme: ScrollbarThemeData(
        thumbColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.dragged)
              ? c.inkMuted
              : s.contains(WidgetState.hovered)
              ? c.inkMuted.withValues(alpha: 0.7)
              : c.inkMuted.withValues(alpha: 0.45),
        ),
        trackColor: WidgetStatePropertyAll(c.hover),
        trackBorderColor: const WidgetStatePropertyAll(Colors.transparent),
        radius: Radius.circular(t.radii.xs),
        thickness: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.hovered) ? CsSpace.s8 : CsSpace.s6,
        ),
        crossAxisMargin: CsSpace.s2,
        mainAxisMargin: CsSpace.s4,
      ),
      // Material's own density for each platform (compact for a mouse):
      // named here so the theme says it.
      visualDensity: VisualDensity.adaptivePlatformDensity,
    );
  }
}
