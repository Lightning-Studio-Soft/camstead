import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/ask_home_section.dart';
import 'package:camstead/features/homes/presentation/widgets/homes_section.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// How long setting up waits for an answer before it goes on without one:
/// nothing here is needed (rule 1).
const _patience = Duration(seconds: 6);

/// How long it looks for a home on this Wi-Fi before it goes on by itself
/// (Continue is there all along): an iPhone asks first.
const _lookPatience = Duration(seconds: 12);

/// Once, while Camstead is being set up: asks whether to sign in, never
/// needed (ADR 0126). Before there's a hub it finds the homes the account
/// has; right after pairing one ([paired]) it's the way back on a new
/// phone. True when setting up goes on: signed in, "Not now", or nothing to
/// ask. False when the person went back, or opened one of their homes.
Future<bool> offerSignIn(BuildContext context, {bool paired = false}) async {
  final g = GetIt.I;
  if (!g.isRegistered<Env>() ||
      !g<Env>().accountsEnabled ||
      !g.isRegistered<AccountCubit>() ||
      !g.isRegistered<LocalPrefs>()) {
    return true;
  }
  final prefs = g<LocalPrefs>();
  if (prefs.getBool(LocalPrefs.kSignInOffered) ?? false) return true;
  final account = g<AccountCubit>();
  if (!account.state.loaded) {
    await account.stream
        .firstWhere((s) => s.loaded)
        .timeout(_patience, onTimeout: () => account.state);
  }
  if (account.state.signedIn) return true;
  await prefs.setBool(LocalPrefs.kSignInOffered, value: true);
  if (!context.mounted) return false;
  final goOn = await context.push<bool>(
    HomesPaths.firstSignInFor(paired: paired),
  );
  return goOn ?? false;
}

/// Right after pairing a hub as its owner, signed in: offers to link it to
/// the account, which is what lets anyone of the home come back by signing
/// in (contracts/homes.md §1). Only a hub nobody linked, and only when the
/// answer comes quickly: Settings → Hub has it too.
Future<void> offerHubLink(BuildContext context) async {
  final g = GetIt.I;
  if (!g.isRegistered<HubSessions>() || !g.isRegistered<AccountCubit>()) {
    return;
  }
  final sessions = g<HubSessions>();
  final hub = sessions.active;
  if (hub == null ||
      sessions.activeHub?.role != HubRole.owner ||
      phoneOnlyActive() ||
      !g<AccountCubit>().state.signedIn ||
      !HubLinkScope.offers(hub)) {
    return;
  }
  final cubit = g<HubLinkCubit>(param1: hub);
  try {
    await cubit.check().timeout(_patience, onTimeout: () {});
    if (cubit.state.status != HubLinkStatus.notLinked || !context.mounted) {
      return;
    }
    await showLinkHubSheet(context, cubit);
  } finally {
    await cubit.close();
  }
}

/// "Want to sign in?" while setting up ([offerSignIn]): the ways to sign
/// in with "Not now" under them. Signed in before there's a hub, the
/// account's homes show, to rejoin; with none, a home on this Wi-Fi to ask
/// to join (contracts/homes.md §2a); with neither, setting up goes on.
class FirstSignInScreen extends StatelessWidget {
  const FirstSignInScreen({this.paired = false, super.key});

  /// Right after pairing a hub.
  final bool paired;

  @override
  Widget build(BuildContext context) => MultiBlocProvider(
    providers: [
      BlocProvider.value(value: GetIt.I<AccountCubit>()),
      BlocProvider(create: (_) => GetIt.I<HomesCubit>()),
    ],
    child: AskHomeScope(child: FirstSignInView(paired: paired)),
  );
}

/// The screen under an [AccountCubit] and a [HomesCubit] from the context.
@visibleForTesting
class FirstSignInView extends StatelessWidget {
  const FirstSignInView({this.paired = false, super.key});

  final bool paired;

  void _goOn(BuildContext context) => context.pop(true);

  /// Signed in: on to setting up, unless the account has homes to rejoin,
  /// or there's one here to ask to join.
  Future<void> _signedIn(BuildContext context) async {
    if (paired) return _goOn(context);
    final homes = context.read<HomesCubit>();
    await homes.load().timeout(_patience, onTimeout: () {});
    if (!context.mounted || homes.state.elsewhere.isNotEmpty) return;
    final ask = context.read<AskHomeCubit?>();
    if (ask != null && (homes.state.homes?.isEmpty ?? false)) {
      // The section under Your homes starts it.
      final s = await ask.stream
          .firstWhere((s) => s.step != AskHomeStep.looking)
          .timeout(_lookPatience, onTimeout: () => ask.state);
      if (!context.mounted) return;
      if (s.step != AskHomeStep.looking && s.step != AskHomeStep.nothing) {
        return;
      }
    }
    _goOn(context);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return HomesListener(
      child: BlocConsumer<AccountCubit, AccountState>(
        listenWhen: (a, b) => !a.signedIn && b.signedIn,
        listener: (context, _) => unawaited(_signedIn(context)),
        builder: (context, s) => Scaffold(
          appBar: const CsAppBar(),
          body: AnimatedSwitcher(
            duration: CsMotion.of(context, CsMotion.base),
            child: s.signedIn
                ? ListView(
                    key: const Key('firstSignIn.homes'),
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
                      Text(l.homesRestoreTitle, style: context.cs.text.title),
                      const SizedBox(height: CsSpace.s4),
                      Text(
                        l.homesRestoreAtHome,
                        style: context.cs.text.body.copyWith(
                          color: context.cs.colors.inkMuted,
                        ),
                      ),
                      const HomesSection(),
                      const SizedBox(height: CsSpace.s24),
                      CsButton.secondary(
                        key: const Key('firstSignIn.continue'),
                        label: l.commonContinue,
                        onPressed: () => _goOn(context),
                      ),
                    ],
                  )
                : AccountSignInOptions(
                    key: const Key('firstSignIn.options'),
                    state: s,
                    title: l.homesFirstTitle,
                    helper: paired
                        ? l.homesFirstHelperPaired
                        : l.homesFirstHelper,
                    emailRoute: HomesPaths.firstSignInEmail,
                    footer: CsButton.ghost(
                      key: const Key('firstSignIn.notNow'),
                      label: l.homesFirstNotNow,
                      expand: true,
                      size: CsButtonSize.large,
                      onPressed: () => _goOn(context),
                    ),
                  ),
          ),
        ),
      ),
    );
  }
}
