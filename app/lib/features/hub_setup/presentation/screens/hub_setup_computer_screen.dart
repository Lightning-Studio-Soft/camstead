import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart'
    show showFoundHub;
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Set up a hub → On a computer (ADR 0103): mycamstead.com's hub page, to
/// open on the computer that will be the hub. Email me (to the account's
/// own address, or a mail draft when signed out), Copy, Share, then Pair
/// hub once it runs.
class HubSetupComputerScreen extends StatelessWidget {
  const HubSetupComputerScreen({super.key});

  @override
  Widget build(BuildContext context) {
    // Read here, not in `create`: a provider's create runs once and can't
    // depend on Localizations.
    final l = context.l10n;
    final link = SiteLinks.hub;
    final message = HubSetupMessage(
      link: link,
      subject: l.hubSetupMailSubject,
      body: l.hubSetupMailBody(link.toString()),
    );
    return BlocProvider(
      create: (_) => GetIt.I<HubSetupCubit>(param1: message),
      child: const HubSetupComputerView(),
    );
  }
}

/// The page under a [HubSetupCubit] from the context.
class HubSetupComputerView extends StatelessWidget {
  const HubSetupComputerView({super.key});

  /// The link as people type it: no scheme.
  static String shown(Uri link) => '${link.host}${link.path}';

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<HubSetupCubit>();
    final steps = [
      l.hubSetupStepOpen,
      l.hubSetupStepFollow,
      l.hubSetupStepPair,
    ];
    return BlocConsumer<HubSetupCubit, HubSetupState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        HubSetupEffect.sent => CsToast.show(
          context,
          l.hubSetupSent(s.sentTo ?? ''),
          kind: CsToastKind.success,
        ),
        HubSetupEffect.copied => CsToast.show(context, l.hubSetupCopied),
        HubSetupEffect.limited => CsToast.show(context, l.hubSetupLimited),
        HubSetupEffect.failed => showFailure(context, s.failure),
        HubSetupEffect.drafted || HubSetupEffect.shared || null => null,
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.hubSetupComputer)),
        body: ListView(
          key: const Key('hubSetup.computerList'),
          padding: CsLayout.inset(
            context,
            const EdgeInsets.fromLTRB(
              CsSpace.screen,
              CsSpace.s8,
              CsSpace.screen,
              CsSpace.s40,
            ),
            max: CsLayout.maxFocused,
          ),
          children: [
            CsEntrance(
              index: 1,
              child: CsCard(
                key: const Key('hubSetup.link'),
                child: Row(
                  children: [
                    Container(
                      width: 40,
                      height: 40,
                      decoration: BoxDecoration(
                        color: t.colors.primaryContainer,
                        borderRadius: t.radii.chipBr,
                      ),
                      child: Icon(
                        CsIconsFill.globe,
                        size: 22,
                        color: t.colors.onPrimaryContainer,
                      ),
                    ),
                    const SizedBox(width: CsSpace.s12),
                    // One line at any text size: an address that breaks
                    // mid-word is hard to type.
                    Expanded(
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        alignment: AlignmentDirectional.centerStart,
                        child: SelectableText(
                          shown(cubit.message.link),
                          key: const Key('hubSetup.linkText'),
                          maxLines: 1,
                          style: t.text.headline.copyWith(
                            color: t.colors.primary,
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: CsSpace.s16),
            for (final (i, step) in steps.indexed)
              CsEntrance(
                index: 2 + i,
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: CsSpace.s6),
                  child: Row(
                    children: [
                      Container(
                        width: 28,
                        height: 28,
                        alignment: Alignment.center,
                        decoration: BoxDecoration(
                          color: t.colors.surfaceRaised,
                          shape: BoxShape.circle,
                          boxShadow: t.shadowSoft,
                        ),
                        child: Text(
                          '${i + 1}',
                          style: t.text.label.copyWith(color: t.colors.primary),
                        ),
                      ),
                      const SizedBox(width: CsSpace.s12),
                      Expanded(child: Text(step, style: t.text.body)),
                    ],
                  ),
                ),
              ),
            const SizedBox(height: CsSpace.s24),
            CsEntrance(
              index: 5,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  CsButton(
                    key: const Key('hubSetup.emailMe'),
                    label: l.hubSetupEmailMe,
                    icon: CsIconsFill.envelope,
                    loading: s.sending,
                    onPressed: () => unawaited(cubit.emailMe()),
                  ),
                  const SizedBox(height: CsSpace.s6),
                  Text(
                    s.signedIn
                        ? l.hubSetupEmailTo(s.accountEmail!)
                        : l.hubSetupEmailDraft,
                    key: const Key('hubSetup.emailHelper'),
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                    textAlign: TextAlign.center,
                  ),
                  const SizedBox(height: CsSpace.s12),
                  Row(
                    children: [
                      Expanded(
                        child: CsButton.secondary(
                          key: const Key('hubSetup.copy'),
                          label: l.hubSetupCopy,
                          icon: CsIcons.copy,
                          onPressed: () => unawaited(cubit.copy()),
                        ),
                      ),
                      // A computer copies (ADR 0109).
                      if (PlatformCaps.current.shareSheet) ...[
                        const SizedBox(width: CsSpace.s12),
                        Expanded(
                          child: CsButton.secondary(
                            key: const Key('hubSetup.share'),
                            label: l.commonShare,
                            icon: CsIcons.shareNetwork,
                            onPressed: () => unawaited(cubit.share()),
                          ),
                        ),
                      ],
                    ],
                  ),
                ],
              ),
            ),
            // The app is on a computer that can be the hub (ADR 0109):
            // this one, with nothing to download.
            if (UseThisComputer.offered()) ...[
              const SizedBox(height: CsSpace.s24),
              const UseThisComputer(),
            ],
            // An answer, not a question (finding 13): once it runs, pair.
            const SizedBox(height: CsSpace.s32),
            CsButton.secondary(
              key: const Key('hubSetup.computerPair'),
              label: l.hubSetupRunning,
              icon: CsIconsBold.qrCode,
              onPressed: () => unawaited(context.push(AppRoutes.pair)),
            ),
          ],
        ),
      ),
    );
  }
}

/// On a computer that can be the hub (ADR 0109): "This computer" on the
/// page about the hub on a computer, as on Welcome. Its own setup, then
/// Settings → Hub.
class UseThisComputer extends StatelessWidget {
  const UseThisComputer({super.key});

  /// A computer whose hub inside the app isn't the active hub yet.
  static bool offered() {
    if (!PlatformCaps.current.desktop || !GetIt.I.isRegistered<PhoneHub>()) {
      return false;
    }
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();
    return phone.canBeHome && !isPhoneHub(phone, sessions.activeHub?.id);
  }

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) => thisDeviceSetup(),
    child: BlocConsumer<PhoneSetupCubit, PhoneSetupState>(
      listenWhen: (a, b) => a.status != b.status,
      listener: (context, s) {
        switch (s.status) {
          case PhoneSetupStatus.done:
            context.go(AppRoutes.cameras);
            unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
          case PhoneSetupStatus.failed:
            CsToast.show(
              context,
              context.l10n.desktopHubFailed,
              kind: CsToastKind.error,
            );
          case PhoneSetupStatus.found:
            unawaited(showFoundHub(context, s.found!.name));
          case PhoneSetupStatus.idle || PhoneSetupStatus.working:
            break;
        }
      },
      builder: (context, s) => CsButton.secondary(
        key: const Key('hubSetup.useThisComputer'),
        label: context.l10n.desktopHubUseThis,
        icon: CsIconsFill.desktop,
        loading: s.status == PhoneSetupStatus.working,
        onPressed: () => unawaited(context.read<PhoneSetupCubit>().setUp()),
      ),
    ),
  );
}
