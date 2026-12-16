import 'dart:async';

import 'package:camstead/core/design/cs_toast.dart';
import 'package:camstead/core/design/side_strip/side_strip.dart';
import 'package:camstead/core/desktop/app_menu_bar.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/app_shortcuts.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/features/doorbell/presentation/widgets/ring_host.dart';
import 'package:camstead/features/lock/presentation/widgets/app_lock_gate.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

class CamsteadApp extends StatefulWidget {
  const CamsteadApp({super.key});

  @override
  State<CamsteadApp> createState() => _CamsteadAppState();
}

class _CamsteadAppState extends State<CamsteadApp> with WidgetsBindingObserver {
  final ThemeCubit _themes = GetIt.I<ThemeCubit>();
  final HubSessions _sessions = GetIt.I<HubSessions>();

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _themes.setPlatformBrightness(
      WidgetsBinding.instance.platformDispatcher.platformBrightness,
    );
    _sessions.removedHubName.addListener(_hubRemoved);
  }

  @override
  void didChangePlatformBrightness() => _themes.setPlatformBrightness(
    WidgetsBinding.instance.platformDispatcher.platformBrightness,
  );

  /// The hub removed this phone (401): say so once.
  void _hubRemoved() {
    final name = _sessions.removedHubName.value;
    final ctx = GetIt.I<GoRouter>().routerDelegate.navigatorKey.currentContext;
    if (name == null || ctx == null) return;
    CsToast.post(
      CsToastMessage(
        AppLocalizations.of(ctx).errorHubRemoved(name),
        kind: CsToastKind.warning,
      ),
    );
    _sessions.removedHubName.value = null;
  }

  @override
  void dispose() {
    _sessions.removedHubName.removeListener(_hubRemoved);
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => BlocProvider.value(
    value: _themes,
    child: BlocBuilder<ThemeCubit, ThemeState>(
      builder: (context, state) {
        final a = state.appearance;
        final theme = ThemeEngine.build(state.active, a);
        return MaterialApp.router(
          onGenerateTitle: (context) => context.l10n.appName,
          debugShowCheckedModeBanner: false,
          theme: theme,
          // The whole app cross-fades (colors, radii, type) on a theme change.
          themeAnimationDuration: CsMotion.slow,
          themeAnimationCurve: CsMotion.baseCurve,
          routerConfig: GetIt.I<GoRouter>(),
          localizationsDelegates: const [
            AppLocalizations.delegate,
            GlobalMaterialLocalizations.delegate,
            GlobalWidgetsLocalizations.delegate,
            GlobalCupertinoLocalizations.delegate,
          ],
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) {
            Intl.defaultLocale = Localizations.localeOf(context).toString();
            final mq = MediaQuery.of(context);
            // Settings → Text size multiplies the system size; Settings →
            // Motion → Reduced turns every animation into a cross-fade.
            return MediaQuery(
              data: mq.copyWith(
                textScaler: _ScaledTextScaler(mq.textScaler, a.textScale),
                disableAnimations:
                    mq.disableAnimations || a.motion == MotionPref.reduced,
              ),
              child: ColoredBox(
                color: Theme.of(context).scaffoldBackgroundColor,
                // App lock covers every route, sheet and toast; a doorbell
                // ring shows over every route, under the toasts.
                // Beside an iPhone Duo's camera the app stops at the strip
                // with iOS's own buttons (ADR 0122).
                child: SideStripFrame(
                  child: AppLockGate(
                    child: CsToastHost(
                      child: RingHost(
                        // Tabs, Esc (ADR 0108); the Mac's menu bar (ADR 0109).
                        child: AppMenuBar(
                          go: (location) => GetIt.I<GoRouter>().go(location),
                          closeWindow: () {
                            if (GetIt.I.isRegistered<DesktopShell>()) {
                              unawaited(GetIt.I<DesktopShell>().closeWindow());
                            }
                          },
                          child: AppShortcuts(
                            go: (location) => GetIt.I<GoRouter>().go(location),
                            child: child ?? const SizedBox.shrink(),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            );
          },
        );
      },
    ),
  );
}

/// The system text scaler times the user's factor.
class _ScaledTextScaler extends TextScaler {
  const _ScaledTextScaler(this.base, this.factor);
  final TextScaler base;
  final double factor;

  @override
  double scale(double fontSize) => base.scale(fontSize) * factor;

  @override
  double get textScaleFactor =>
      // TextScaler still declares this deprecated getter.
      // ignore: deprecated_member_use
      base.textScaleFactor * factor;

  @override
  bool operator ==(Object other) =>
      other is _ScaledTextScaler &&
      other.base == base &&
      other.factor == factor;

  @override
  int get hashCode => Object.hash(base, factor);
}
