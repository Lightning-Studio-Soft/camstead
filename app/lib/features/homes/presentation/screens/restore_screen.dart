import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/homes_section.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Welcome → Restore (contracts/homes.md §2): after a reinstall, sign in to
/// the account, then rejoin its homes as owner from the home network. A
/// rejoined home opens.
class RestoreScreen extends StatelessWidget {
  const RestoreScreen({super.key});

  @override
  Widget build(BuildContext context) => MultiBlocProvider(
    providers: [
      BlocProvider.value(value: GetIt.I<AccountCubit>()),
      BlocProvider(create: (_) => GetIt.I<HomesCubit>()),
    ],
    child: const RestoreView(),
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
                          l.homesRestoreAtHome,
                          style: context.cs.text.body.copyWith(
                            color: context.cs.colors.inkMuted,
                          ),
                        ),
                      ),
                      const CsEntrance(index: 1, child: HomesSection()),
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
