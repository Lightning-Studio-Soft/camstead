import 'dart:ui' show ImageFilter;

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/screens/lock_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart' show PredictiveBackEvent;
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Wraps the whole app (`MaterialApp.router`'s builder, above the router):
/// the lock screen covers every route, dialog and sheet while locked, and
/// the back button can't reach them. Feeds app lifecycle changes to
/// [AppLockCubit] and provides it to every route. On iOS, with "Hide in app
/// switcher", a blur covers the app while it isn't active.
class AppLockGate extends StatefulWidget {
  const AppLockGate({required this.child, this.cubit, super.key});

  final Widget child;

  /// Defaults to the app's (GetIt).
  final AppLockCubit? cubit;

  @override
  State<AppLockGate> createState() => _AppLockGateState();
}

class _AppLockGateState extends State<AppLockGate> with WidgetsBindingObserver {
  late final AppLockCubit _lock = widget.cubit ?? GetIt.I<AppLockCubit>();
  final _lockNavigator = GlobalKey<NavigatorState>(debugLabel: 'lock');
  AppLifecycleState? _life;

  @override
  void initState() {
    super.initState();
    // Registered before the router's back button dispatcher (the router is
    // below this widget), so a locked app sees the back button first.
    WidgetsBinding.instance.addObserver(this);
    _life = WidgetsBinding.instance.lifecycleState;
    if (_lock.state.locked) _reportBack();
  }

  /// What the app's navigators last said about popping.
  bool _appCanPop = false;

  /// Android sends back presses to Flutter only while a navigator says it
  /// can pop; otherwise it closes the app. Locked, the gate says it can
  /// (and [didPopRoute] keeps the presses); unlocked, the app's own answer
  /// goes through again.
  bool _onAppNavigation(NavigationNotification n) {
    _appCanPop = n.canHandlePop;
    if (!_lock.state.locked) return false;
    if (!n.canHandlePop) {
      const NavigationNotification(canHandlePop: true).dispatch(context);
    }
    return !n.canHandlePop;
  }

  void _reportBack() => WidgetsBinding.instance.addPostFrameCallback((_) {
    if (!mounted) return;
    NavigationNotification(canHandlePop: _lock.state.locked || _appCanPop)
        .dispatch(context);
  });

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _lock.biometricReason = context.l10n.lockBiometricsReason;
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    setState(() => _life = state);
    _lock.lifecycleChanged(state);
  }

  @override
  Future<bool> didPopRoute() async {
    if (!_lock.state.locked) return false;
    // Closes the "Forgot it?" sheet; never the app's routes.
    await _lockNavigator.currentState?.maybePop();
    return true;
  }

  @override
  bool handleStartBackGesture(PredictiveBackEvent backEvent) =>
      _lock.state.locked;

  @override
  Widget build(BuildContext context) => BlocProvider.value(
    value: _lock,
    child: BlocConsumer<AppLockCubit, AppLockState>(
      listenWhen: (a, b) => a.locked != b.locked,
      listener: (context, s) => _reportBack(),
      buildWhen: (a, b) =>
          a.locked != b.locked ||
          a.authenticating != b.authenticating ||
          a.settings.hideInSwitcher != b.settings.hideInSwitcher,
      builder: (context, s) {
        final cover =
            PlatformCaps.current.isIOS &&
            s.settings.hideInSwitcher &&
            _life != null &&
            _life != AppLifecycleState.resumed &&
            !s.authenticating;
        return Stack(
          fit: StackFit.expand,
          children: [
            // The same widgets locked or not, so the app keeps its state.
            ExcludeFocus(
              excluding: s.locked,
              child: ExcludeSemantics(
                excluding: s.locked,
                child: IgnorePointer(
                  ignoring: s.locked,
                  child: TickerMode(
                    enabled: !s.locked,
                    child: NotificationListener<NavigationNotification>(
                      onNotification: _onAppNavigation,
                      child: widget.child,
                    ),
                  ),
                ),
              ),
            ),
            AnimatedSwitcher(
              // Appears at once (nothing may show first); fades away.
              duration: Duration.zero,
              reverseDuration: CsMotion.of(context, CsMotion.base),
              switchOutCurve: CsMotion.exitCurve,
              transitionBuilder: (child, a) => FadeTransition(
                opacity: a,
                child: CsMotion.reduce(context)
                    ? child
                    : ScaleTransition(
                        scale: Tween<double>(begin: 1.06, end: 1).animate(a),
                        child: child,
                      ),
              ),
              child: s.locked
                  // Its navigator (one page) would tell Android there's
                  // nothing to pop, and that answer would outlive the lock.
                  ? NotificationListener<NavigationNotification>(
                      onNotification: (_) => true,
                      child: SideStripCover(
                        child: _LockLayer(navigatorKey: _lockNavigator),
                      ),
                    )
                  : const SizedBox.shrink(),
            ),
            if (cover) const PrivacyCover(),
          ],
        );
      },
    ),
  );
}

/// The lock screen with its own navigator, so the "Forgot it?" sheet and
/// tooltips work above the app's.
class _LockLayer extends StatelessWidget {
  const _LockLayer({required this.navigatorKey});
  final GlobalKey<NavigatorState> navigatorKey;

  @override
  Widget build(BuildContext context) => HeroControllerScope.none(
    child: Navigator(
      key: navigatorKey,
      onGenerateRoute: (_) => PageRouteBuilder<void>(
        transitionDuration: Duration.zero,
        pageBuilder: (_, _, _) => const LockScreen(),
      ),
    ),
  );
}

/// Hides the app in the iOS app switcher: blurred, under the theme's
/// background and a lock.
class PrivacyCover extends StatelessWidget {
  const PrivacyCover({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Semantics(
      label: context.l10n.lockLocked,
      child: ClipRect(
        child: BackdropFilter(
          key: const Key('lock.privacyCover'),
          filter: ImageFilter.blur(sigmaX: CsSpace.s32, sigmaY: CsSpace.s32),
          child: ColoredBox(
            color: t.colors.bg.withValues(alpha: 0.82),
            child: Center(
              child: Icon(
                CsIconsFill.lockKey,
                size: CsSpace.s48,
                color: t.colors.primary,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
