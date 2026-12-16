import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_choice_cubit.dart';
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

/// Builds the cubit behind step 2's Send link, Copy and Email me for one
/// [HubSetupMessage] (tests pass fakes).
typedef HubSetupSender = HubSetupCubit Function(HubSetupMessage message);

/// Set up a hub (ADR 0103), a guide in four steps (2026-12-05): pick
/// what stays home, get Camstead on it (Send link: its section of
/// mycamstead.com/hub, since the download is for that other device), make
/// it the hub, then scan its code. This device, when it can be the hub, is
/// the first pick and needs nothing more.
///
/// [away]: opened from Phone only away from home, where this phone is with
/// its owner, so it isn't offered. [fromPair]: opened from Pair's "No hub
/// yet?", so Scan code goes back to that Pair.
class HubSetupScreen extends StatelessWidget {
  const HubSetupScreen({this.away = false, this.fromPair = false, super.key});

  final bool away;

  /// Opened from Pair's "No hub yet?": Scan code goes back to it.
  final bool fromPair;

  @override
  Widget build(BuildContext context) {
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();
    return MultiBlocProvider(
      providers: [
        BlocProvider(create: (_) => thisDeviceSetup()),
        BlocProvider(create: (_) => HubChoiceCubit()),
      ],
      child: HubSetupView(
        thisPhone: !away && phone.canBeHome,
        onPhone: isPhoneHub(phone, sessions.activeHub?.id),
        phoneOnly: phoneOnlyActive(),
        fromPair: fromPair,
        sender: (message) => GetIt.I<HubSetupCubit>(param1: message),
      ),
    );
  }
}

/// The guide under a [PhoneSetupCubit] and a [HubChoiceCubit] from the
/// context.
class HubSetupView extends StatelessWidget {
  const HubSetupView({
    required this.thisPhone,
    required this.sender,
    this.onPhone = false,
    this.phoneOnly = false,
    this.fromPair = false,
    super.key,
  });

  /// "Use this phone": Android, at home; "Use this computer" on a
  /// computer.
  final bool thisPhone;

  /// The active hub is already the one inside this app: Use as hub is a
  /// switch in its Settings → Hub.
  final bool onPhone;

  /// This phone runs the cameras with no hub: the intro says what a hub
  /// adds, and step 4 that the cameras move to it (Pair's Move your
  /// cameras?, ADR 0018).
  final bool phoneOnly;

  /// Over the Pair that opened it (`HubSetupPaths.fromPair`): Scan code
  /// pops back to that Pair rather than pushing a second one.
  final bool fromPair;

  final HubSetupSender sender;

  void _usePhone(BuildContext context) {
    if (onPhone) {
      unawaited(context.push(SettingsPaths.hub));
      return;
    }
    // No hub yet: start the one inside the app as for Phone only, then
    // Settings → Hub, where Use as hub makes it the home's (a computer's
    // is the home's at once).
    unawaited(context.read<PhoneSetupCubit>().setUp());
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final computer = PlatformCaps.current.desktop;
    final choice = context.watch<HubChoiceCubit>().state;
    final thisDevice = BlocBuilder<PhoneSetupCubit, PhoneSetupState>(
      builder: (context, s) {
        final working = s.status == PhoneSetupStatus.working;
        return CsRow(
          key: const Key('hubSetup.thisPhone'),
          icon: computer ? CsIconsFill.desktop : CsIconsFill.deviceMobile,
          title: computer ? l.desktopHubSetUpThis : l.hubSetupThisPhone,
          subtitle: computer
              ? l.desktopHubSetUpThisHelper
              : l.hubSetupThisPhoneHelper,
          showChevron: !working,
          trailing: working
              ? const SizedBox.square(
                  dimension: CsSpace.s20,
                  child: CircularProgressIndicator(strokeWidth: 2),
                )
              : null,
          onTap: working ? null : () => _usePhone(context),
        );
      },
    );
    Widget pick(
      HubChoice c, {
      required String key,
      required IconData icon,
      required String title,
      required String subtitle,
    }) {
      final on = c == choice;
      return CsRow(
        key: Key('hubSetup.$key'),
        icon: icon,
        title: title,
        subtitle: subtitle,
        showChevron: false,
        trailing: Icon(
          on ? CsIconsFill.checkCircle : CsIcons.circle,
          color: on ? t.colors.primary : t.colors.inkMuted,
        ),
        onTap: () => context.read<HubChoiceCubit>().pick(c),
      );
    }

    return BlocListener<PhoneSetupCubit, PhoneSetupState>(
      listenWhen: (a, b) => a.status != b.status,
      listener: (context, s) {
        switch (s.status) {
          case PhoneSetupStatus.done:
            context.go(AppRoutes.cameras);
            unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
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
      child: Scaffold(
        appBar: CsAppBar(title: Text(l.hubSetupTitle)),
        body: ListView(
          key: const Key('hubSetup.list'),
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
            Text(
              phoneOnly ? l.hubSetupIntroPhone : l.hubSetupIntro,
              key: const Key('hubSetup.intro'),
              style: t.text.body.copyWith(color: t.colors.inkMuted),
            ),
            const SizedBox(height: CsSpace.s20),
            CsEntrance(
              index: 1,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  HubSetupStepTitle(number: 1, text: l.hubSetupStepPick),
                  const SizedBox(height: CsSpace.s8),
                  CsGroup(
                    children: [
                      // This device needs no download: it comes first.
                      if (thisPhone) thisDevice,
                      pick(
                        HubChoice.computer,
                        key: 'computer',
                        icon: CsIconsFill.desktop,
                        title: computer && thisPhone
                            ? l.desktopHubAnotherComputer
                            : l.settingsHubOnlyComputer,
                        subtitle: l.hubSetupComputerHelper,
                      ),
                      pick(
                        HubChoice.androidPhone,
                        key: 'oldPhone',
                        icon: CsIconsFill.deviceMobile,
                        title: l.settingsHubOnlyOldPhone,
                        subtitle: l.settingsHubOnlyOldPhoneHelper,
                      ),
                      pick(
                        HubChoice.linux,
                        key: 'linux',
                        icon: CsIconsFill.hardDrives,
                        title: l.hubSetupPi,
                        subtitle: l.hubSetupPiHelper,
                      ),
                    ],
                  ),
                ],
              ),
            ),
            const SizedBox(height: CsSpace.s24),
            CsEntrance(
              index: 2,
              child: AnimatedSwitcher(
                duration: CsMotion.of(context, CsMotion.base),
                switchInCurve: CsMotion.slowCurve,
                switchOutCurve: CsMotion.exitCurve,
                layoutBuilder: (current, previous) => Stack(
                  alignment: Alignment.topCenter,
                  children: [...previous, ?current],
                ),
                child: _ChoiceSteps(
                  key: ValueKey(choice),
                  choice: choice,
                  phoneOnly: phoneOnly,
                  fromPair: fromPair,
                  sender: sender,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Steps 2 to 4 for one [choice]: Send link (its section of the hub
/// page), the button that makes it the hub, and Scan code.
class _ChoiceSteps extends StatelessWidget {
  const _ChoiceSteps({
    required this.choice,
    required this.phoneOnly,
    required this.fromPair,
    required this.sender,
    super.key,
  });

  final HubChoice choice;
  final bool phoneOnly;
  final bool fromPair;
  final HubSetupSender sender;

  /// The link as people type it: no scheme.
  static String shown(Uri link) =>
      '${link.host}${link.path}${link.hasFragment ? '#${link.fragment}' : ''}';

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final link = choice.link;
    final message = HubSetupMessage(
      link: link,
      subject: l.hubSetupMailSubject,
      body: l.hubSetupShareText(link.toString()),
    );
    return BlocProvider(
      create: (_) => sender(message),
      child: _ChoiceStepsView(
        choice: choice,
        link: shown(link),
        phoneOnly: phoneOnly,
        fromPair: fromPair,
      ),
    );
  }
}

class _ChoiceStepsView extends StatelessWidget {
  const _ChoiceStepsView({
    required this.choice,
    required this.link,
    required this.phoneOnly,
    required this.fromPair,
  });

  final HubChoice choice;
  final String link;
  final bool phoneOnly;
  final bool fromPair;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<HubSetupCubit>();
    final scanner = PlatformCaps.current.qrScanner;
    Widget helper(String text, {Key? key}) => Padding(
      padding: const EdgeInsetsDirectional.only(
        start: HubSetupStepTitle.indent,
        top: CsSpace.s4,
      ),
      child: Text(
        text,
        key: key,
        style: t.text.body.copyWith(color: t.colors.inkMuted),
      ),
    );
    final (get, make, scan) = switch (choice) {
      HubChoice.computer => (
        l.hubSetupGetComputer,
        l.hubSetupMakeComputer,
        l.hubSetupScanComputer,
      ),
      HubChoice.androidPhone => (
        l.hubSetupGetAndroid,
        l.hubSetupMakeAndroid,
        l.hubSetupScanAndroid,
      ),
      HubChoice.linux => (l.hubSetupGetPi, l.hubSetupMakePi, l.hubSetupScanPi),
    };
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
      builder: (context, s) => Column(
        key: Key('hubSetup.steps.${choice.anchor}'),
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          HubSetupStepTitle(number: 2, text: l.hubSetupStepGet),
          helper(get, key: const Key('hubSetup.get')),
          Padding(
            padding: const EdgeInsetsDirectional.only(
              start: HubSetupStepTitle.indent,
              top: CsSpace.s8,
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                // One line at any text size: an address that breaks
                // mid-word is hard to type.
                FittedBox(
                  fit: BoxFit.scaleDown,
                  alignment: AlignmentDirectional.centerStart,
                  child: SelectableText(
                    link,
                    key: const Key('hubSetup.linkText'),
                    maxLines: 1,
                    style: t.text.label.copyWith(color: t.colors.primary),
                  ),
                ),
                const SizedBox(height: CsSpace.s8),
                Wrap(
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s8,
                  children: [
                    // A computer has no share sheet: it copies (ADR 0109).
                    if (PlatformCaps.current.shareSheet)
                      CsButton.secondary(
                        key: const Key('hubSetup.share'),
                        label: l.hubSetupSendLink,
                        icon: CsIcons.shareNetwork,
                        size: CsButtonSize.compact,
                        expand: false,
                        onPressed: () => unawaited(cubit.share()),
                      )
                    else
                      CsButton.secondary(
                        key: const Key('hubSetup.copy'),
                        label: l.hubSetupCopy,
                        icon: CsIcons.copy,
                        size: CsButtonSize.compact,
                        expand: false,
                        onPressed: () => unawaited(cubit.copy()),
                      ),
                    CsButton.ghost(
                      key: const Key('hubSetup.emailMe'),
                      label: l.hubSetupEmailMe,
                      icon: CsIconsFill.envelope,
                      size: CsButtonSize.compact,
                      expand: false,
                      loading: s.sending,
                      onPressed: () => unawaited(cubit.emailMe()),
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: CsSpace.s20),
          HubSetupStepTitle(number: 3, text: l.hubSetupStepMake),
          helper(make, key: const Key('hubSetup.make')),
          const SizedBox(height: CsSpace.s20),
          HubSetupStepTitle(
            number: 4,
            text: scanner ? l.hubSetupStepScan : l.hubSetupStepPairLink,
          ),
          helper(scan, key: const Key('hubSetup.scanHelper')),
          if (phoneOnly)
            helper(l.hubSetupMoveNext, key: const Key('hubSetup.moveNext')),
          const SizedBox(height: CsSpace.s24),
          CsButton(
            key: const Key('hubSetup.pair'),
            label: scanner ? l.hubSetupScan : l.pairingPairHub,
            icon: CsIconsBold.qrCode,
            onPressed: () => fromPair
                ? context.pop()
                : unawaited(context.push(AppRoutes.pair)),
          ),
        ],
      ),
    );
  }
}

/// A step's number in a circle, then its headline.
class HubSetupStepTitle extends StatelessWidget {
  const HubSetupStepTitle({
    required this.number,
    required this.text,
    super.key,
  });

  final int number;
  final String text;

  /// The circle and its gap: where a step's lines start.
  static const double indent = CsSpace.s32 + CsSpace.s12;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Row(
      children: [
        Container(
          width: CsSpace.s32,
          height: CsSpace.s32,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: t.colors.surfaceRaised,
            shape: BoxShape.circle,
            boxShadow: t.shadowSoft,
          ),
          child: Text(
            '$number',
            style: t.text.label.copyWith(color: t.colors.primary),
          ),
        ),
        const SizedBox(width: CsSpace.s12),
        Expanded(child: Text(text, style: t.text.headline)),
      ],
    );
  }
}
