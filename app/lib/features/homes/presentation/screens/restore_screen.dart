import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/ask_home_section.dart';
import 'package:camstead/features/homes/presentation/widgets/homes_section.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Welcome → Restore (contracts/homes.md §2): after a reinstall or on a new
/// phone, sign in to the account, then rejoin its homes from the home
/// network. A rejoined home opens; with none, it finds the home on this
/// Wi-Fi and asks its owner (§2a), or scans an invite.
class RestoreScreen extends StatelessWidget {
  const RestoreScreen({super.key});

  @override
  Widget build(BuildContext context) => MultiBlocProvider(
    providers: [
      BlocProvider.value(value: GetIt.I<AccountCubit>()),
      BlocProvider(create: (_) => GetIt.I<HomesCubit>()),
    ],
    child: const AskHomeScope(child: RestoreView()),
  );
}

/// The screen under an [AccountCubit] and a [HomesCubit] from the context.
@visibleForTesting
class RestoreView extends StatefulWidget {
  const RestoreView({super.key});

  @override
  State<RestoreView> createState() => _RestoreViewState();
}

class _RestoreViewState extends State<RestoreView> {
  @override
  void initState() {
    super.initState();
    if (context.read<AccountCubit>().state.signedIn) {
      unawaited(context.read<HomesCubit>().load());
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    // Nobody gave the hub this account: the way in is its owner's yes, or
    // an invite.
    final none = context.select<HomesCubit, bool>(
      (c) => c.state.homes?.isEmpty ?? false,
    );
    final ask = none && context.read<AskHomeCubit?>() != null;
    return HomesListener(
      child: BlocConsumer<AccountCubit, AccountState>(
        listenWhen: (a, b) => a.signedIn != b.signedIn,
        listener: (context, s) {
          final homes = context.read<HomesCubit>();
          s.signedIn ? unawaited(homes.load()) : homes.clear();
        },
        builder: (context, s) => Scaffold(
          appBar: CsAppBar(title: Text(l.homesRestore)),
          body: AnimatedSwitcher(
            duration: CsMotion.of(context, CsMotion.base),
            child: s.signedIn
                ? ListView(
                    key: const Key('restore.homes'),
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
                      CsEntrance(
                        child: Text(
                          l.homesRestoreTitle,
                          style: context.cs.text.title,
                        ),
                      ),
                      const SizedBox(height: CsSpace.s4),
                      CsEntrance(
                        child: Text(
                          ask
                              ? l.homesNone
                              : none
                              ? l.homesEmptyHelper
                              : l.homesRestoreAtHome,
                          style: context.cs.text.body.copyWith(
                            color: context.cs.colors.inkMuted,
                          ),
                        ),
                      ),
                      CsEntrance(
                        index: 1,
                        child: ask
                            ? const AskHomeSection()
                            : const HomesSection(),
                      ),
                      if (none) ...[
                        SizedBox(height: ask ? CsSpace.s12 : CsSpace.s24),
                        CsEntrance(index: 2, child: _ScanInvite(second: ask)),
                      ],
                      const SizedBox(height: CsSpace.s24),
                      CsEntrance(
                        index: 3,
                        child: _WhoseAccount(account: s.account!),
                      ),
                    ],
                  )
                : AccountSignInOptions(
                    key: const Key('restore.signIn'),
                    state: s,
                    title: l.homesRestoreTitle,
                    helper: l.homesRestoreHelper,
                    icon: CsIconsFill.houseLine,
                    emailRoute: HomesPaths.restoreEmail,
                  ),
          ),
        ),
      ),
    );
  }
}

/// The other way in: the button there, or [second] to asking the owner.
class _ScanInvite extends StatelessWidget {
  const _ScanInvite({required this.second});

  final bool second;

  @override
  Widget build(BuildContext context) {
    const key = Key('restore.invite');
    final label = context.l10n.homesScanInvite;
    void scan() => unawaited(context.push(AppRoutes.pair));
    return second
        ? CsButton.ghost(
            key: key,
            label: label,
            icon: CsIconsBold.qrCode,
            expand: true,
            size: CsButtonSize.large,
            onPressed: scan,
          )
        : CsButton(
            key: key,
            label: label,
            icon: CsIconsBold.qrCode,
            onPressed: scan,
          );
  }
}

/// Who is signed in, and the way to another account: an iPhone stays signed in
/// through a reinstall, so the homes may be someone else's, or nobody's.
class _WhoseAccount extends StatelessWidget {
  const _WhoseAccount({required this.account});

  final Account account;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final who = account.email ?? account.displayName;
    return Column(
      children: [
        if (who != null)
          Text(
            l.homesSignedInAs(who),
            key: const Key('restore.account'),
            style: context.cs.text.caption.copyWith(
              color: context.cs.colors.inkMuted,
            ),
            textAlign: TextAlign.center,
          ),
        CsButton.ghost(
          key: const Key('restore.switch'),
          label: l.homesSwitchAccount,
          onPressed: () => unawaited(context.read<AccountCubit>().signOut()),
        ),
      ],
    );
  }
}
