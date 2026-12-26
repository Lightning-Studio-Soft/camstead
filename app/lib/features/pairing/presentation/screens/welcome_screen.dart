import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/screens/first_sign_in_screen.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/onboarding/presentation/widgets/os_prompts.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/welcome_art.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// First launch: one short headline and one "Get started" that takes the
/// shortest path for this device (2026-12-04): the hub inside the
/// app on a phone (ADR 0018) or a computer (ADR 0109) that can run it, Set
/// up a hub (ADR 0103) elsewhere. "Sign in" under it, for someone who had a
/// home before. Then the links: "I have a hub" (pair) and "Try demo", which
/// runs the whole app on bundled pictures.
class WelcomeScreen extends StatelessWidget {
  const WelcomeScreen({super.key});

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) => thisDeviceSetup(),
    child: const WelcomeView(),
  );
}

/// The screen under a [PhoneSetupCubit] from the context.
@visibleForTesting
class WelcomeView extends StatefulWidget {
  const WelcomeView({super.key});

  @override
  State<WelcomeView> createState() => _WelcomeViewState();
}

class _WelcomeViewState extends State<WelcomeView> {
  /// The art's most, as a share of the screen's height: smaller since Hub
  /// setup joined the buttons (2026-10-25), so "Try demo" still shows on a
  /// 6.3-inch iPhone.
  static const _artShare = 0.17;

  /// Large text (iPhone's Text Size past the middle, or Display Zoom with it):
  /// the art goes and what the app does moves under the buttons, so "Sign in"
  /// still shows without scrolling (2026-12-26).
  static bool _large(BuildContext context) =>
      MediaQuery.textScalerOf(context).scale(16) / 16 > 1.2;

  var _startingDemo = false;

  Future<void> _demo() async {
    setState(() => _startingDemo = true);
    await GetIt.I<HubSessions>().startDemo();
    if (mounted) context.go(AppRoutes.cameras);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final phone = GetIt.I<PhoneHub>();
    final features = [
      (CsIconsFill.videoCamera, l.pairingFeatureLive),
      (CsIconsFill.bellRinging, l.pairingFeatureAlerts),
      (CsIconsFill.lockKey, l.pairingFeaturePrivate),
    ];
    final large = _large(context);
    // After the buttons with large text, so they count on from them.
    final featureRows = [
      for (final (i, (icon, text)) in features.indexed)
        CsEntrance(
          index: (large ? 10 : 3) + i,
          child: Padding(
            padding: const EdgeInsets.symmetric(vertical: CsSpace.s4),
            child: Row(
              children: [
                Container(
                  width: 36,
                  height: 36,
                  decoration: BoxDecoration(
                    color: t.colors.surfaceRaised,
                    borderRadius: t.radii.chipBr,
                    boxShadow: t.shadowSoft,
                  ),
                  child: Icon(icon, size: 19, color: t.colors.primary),
                ),
                const SizedBox(width: CsSpace.s12),
                Expanded(child: Text(text, style: t.text.body)),
              ],
            ),
          ),
        ),
    ];
    return Scaffold(
      body: SideStripWash(
        background: DecoratedBox(decoration: BoxDecoration(gradient: t.hero)),
        child: SafeArea(
          child: LayoutBuilder(
            builder: (context, box) => SingleChildScrollView(
              padding: CsLayout.inset(
                context,
                const EdgeInsets.fromLTRB(
                  CsSpace.screen,
                  CsSpace.s16,
                  CsSpace.screen,
                  CsSpace.s16,
                ),
                max: CsLayout.maxFocused,
              ),
              child: ConstrainedBox(
                constraints: BoxConstraints(
                  minHeight: box.maxHeight - CsSpace.s40,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    // At most a share of the height, so "Try demo" shows
                    // without scrolling on a 6.3-inch iPhone (2026-10-18).
                    if (!large) ...[
                      Center(
                        child: ConstrainedBox(
                          constraints: BoxConstraints(
                            maxHeight: box.maxHeight * _artShare,
                          ),
                          child: WelcomeArt(
                            liveLabel: l.liveBadge,
                            personLabel: l.kindPerson,
                          ),
                        ),
                      ),
                      const SizedBox(height: CsSpace.s16),
                    ],
                    CsEntrance(
                      index: 1,
                      child: Text(
                        l.pairingWelcomeTitle,
                        key: const Key('welcome.title'),
                        style: t.text.display,
                        textAlign: TextAlign.center,
                      ),
                    ),
                    const SizedBox(height: CsSpace.s8),
                    CsEntrance(
                      index: 2,
                      child: Text(
                        l.pairingWelcomeHelper,
                        style: t.text.body.copyWith(color: t.colors.inkMuted),
                        textAlign: TextAlign.center,
                      ),
                    ),
                    if (!large) ...[
                      const SizedBox(height: CsSpace.s24),
                      ...featureRows,
                    ],
                    const SizedBox(height: CsSpace.s20),
                    // One way to start (2026-12-04): this device
                    // when it can be the hub, else Set up a hub.
                    CsEntrance(
                      index: 6,
                      child: _GetStarted(
                        thisDevice: phone.available,
                        onDone: () {
                          context.go(AppRoutes.cameras);
                          unawaited(
                            GetIt.I<GoRouter>().push(
                              AppRoutes.addCameraFirstRun,
                            ),
                          );
                        },
                      ),
                    ),
                    if (GetIt.I.isRegistered<Env>() &&
                        GetIt.I<Env>().accountsEnabled) ...[
                      const SizedBox(height: CsSpace.s12),
                      const CsEntrance(index: 7, child: _SignIn()),
                    ],
                    const SizedBox(height: CsSpace.s8),
                    CsEntrance(
                      index: 9,
                      child: Wrap(
                        alignment: WrapAlignment.center,
                        children: [
                          CsButton.ghost(
                            key: const Key('welcome.pair'),
                            label: l.pairingHaveHub,
                            size: CsButtonSize.large,
                            onPressed: () =>
                                unawaited(context.push(AppRoutes.pair)),
                          ),
                          CsButton.ghost(
                            key: const Key('welcome.demo'),
                            label: l.pairingTryDemo,
                            loading: _startingDemo,
                            size: CsButtonSize.large,
                            onPressed: _demo,
                          ),
                        ],
                      ),
                    ),
                    if (large) ...[
                      const SizedBox(height: CsSpace.s16),
                      ...featureRows,
                    ],
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// "Sign in", on a new phone or after a reinstall: then rejoin a home from its
/// network (contracts/homes.md §2). A button that says so, always here: as a
/// small "Restore" link nobody found it (2026-12-26). Signed in already
/// (a reinstall keeps it on an iPhone), "Your homes" opens them.
class _SignIn extends StatelessWidget {
  const _SignIn();

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    Widget button({required bool signedIn}) => CsButton.secondary(
      key: const Key('welcome.restore'),
      label: signedIn ? l.homesTitle : l.accountSignIn,
      onPressed: () => unawaited(context.push(HomesPaths.restore)),
    );
    if (!GetIt.I.isRegistered<AccountCubit>()) return button(signedIn: false);
    return BlocBuilder<AccountCubit, AccountState>(
      bloc: GetIt.I<AccountCubit>(),
      buildWhen: (a, b) => a.signedIn != b.signedIn,
      builder: (context, s) => button(signedIn: s.signedIn),
    );
  }
}

/// "Get started", the one way in (2026-12-04): the shortest path for
/// this device. Where the hub can run in the app ([PhoneHub.available]) it
/// starts it and pairs ("This phone", ADR 0018; on a computer "This
/// computer", ADR 0109, where a hub already running is offered instead);
/// elsewhere it opens Set up a hub (ADR 0103). The line under it says which.
/// The first time, it asks whether to sign in on the way (ADR 0126).
class _GetStarted extends StatelessWidget {
  const _GetStarted({required this.thisDevice, required this.onDone});

  final bool thisDevice;
  final VoidCallback onDone;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final computer = PlatformCaps.current.desktop;
    final phone = GetIt.I<PhoneHub>();
    Widget column({required VoidCallback onPressed, bool loading = false}) =>
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            CsButton(
              key: const Key('welcome.start'),
              label: l.pairingGetStarted,
              icon: CsIconsBold.arrowRight,
              loading: loading,
              onPressed: onPressed,
            ),
            const SizedBox(height: CsSpace.s6),
            Text(
              switch ((thisDevice, phone.unsupported, computer)) {
                (true, _, true) => l.desktopHubUseThisHelper,
                (true, _, false) => l.pairingPhoneOnlyHelper,
                (false, true, true) when phone.needsKeyring =>
                  l.desktopHubNeedsKeyring,
                (false, true, true) => l.desktopHubCantRun,
                (false, true, false) => l.commonPhoneCantRunHub,
                (false, false, _) => l.pairingSetUpHubHelper,
              },
              key: const Key('welcome.startHelper'),
              style: t.text.caption.copyWith(color: t.colors.inkMuted),
              textAlign: TextAlign.center,
            ),
          ],
        );
    // No hub here: Set up a hub, and no setup cubit to read.
    if (!thisDevice) {
      return column(
        onPressed: () async {
          if (!await agreeToTermsBeforeSetup() || !context.mounted) return;
          if (!await offerSignIn(context) || !context.mounted) return;
          unawaited(context.push(HubSetupPaths.root));
        },
      );
    }
    return BlocConsumer<PhoneSetupCubit, PhoneSetupState>(
      listenWhen: (a, b) => a.status != b.status,
      listener: (context, s) {
        switch (s.status) {
          case PhoneSetupStatus.done:
            onDone();
          case PhoneSetupStatus.failed:
            CsToast.show(
              context,
              computer ? l.desktopHubFailed : l.pairingPhoneFailed,
              kind: CsToastKind.error,
            );
          case PhoneSetupStatus.found:
            unawaited(showFoundHub(context, s.found!.name));
          case PhoneSetupStatus.idle || PhoneSetupStatus.working:
            break;
        }
      },
      builder: (context, s) => column(
        loading: s.status == PhoneSetupStatus.working,
        onPressed: () async {
          final cubit = context.read<PhoneSetupCubit>();
          if (!await agreeToTermsBeforeSetup() || !context.mounted) return;
          if (!await offerSignIn(context) || !context.mounted) return;
          // A computer becomes the hub: say why before the system asks.
          if (computer && !await explainOsPrompt(context)) return;
          unawaited(cubit.setUp());
        },
      ),
    );
  }
}

/// A hub already runs on this computer (ADR 0109): pair with it, since one
/// computer runs one hub. Pair hub opens the pair screen, where its link
/// (`camstead-hub pair`) goes.
Future<void> showFoundHub(BuildContext context, String name) async {
  final l = context.l10n;
  final pair = await showCsConfirm(
    context,
    title: l.desktopHubFoundTitle,
    helper: l.desktopHubFoundHelper(name),
    confirmLabel: l.pairingPairHub,
    cancelLabel: l.commonCancel,
    destructive: false,
    confirmKey: const Key('welcome.foundPair'),
  );
  if (pair && context.mounted) unawaited(context.push(AppRoutes.pair));
}
