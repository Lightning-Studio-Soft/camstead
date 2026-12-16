import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/widgets/device_icon.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/widgets/account_labels.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/settings_sync_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/homes_section.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_row.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Settings → Account: the ways to sign in, or the signed-in account with
/// its phones, signing out and deleting it.
class AccountScreen extends StatelessWidget {
  const AccountScreen({super.key});

  @override
  Widget build(BuildContext context) => MultiBlocProvider(
    providers: [
      BlocProvider.value(value: GetIt.I<AccountCubit>()),
      BlocProvider(create: (_) => GetIt.I<HomesCubit>()),
      BlocProvider.value(value: GetIt.I<SettingsSyncCubit>()),
    ],
    child: const AccountView(homes: true),
  );
}

/// The screen under an [AccountCubit] from the context. With [homes], the
/// signed-in account also shows its homes, requests and settings sync
/// (a [HomesCubit] and a [SettingsSyncCubit] from the context too).
@visibleForTesting
class AccountView extends StatefulWidget {
  const AccountView({this.homes = false, super.key});

  final bool homes;

  @override
  State<AccountView> createState() => _AccountViewState();
}

class _AccountViewState extends State<AccountView> {
  @override
  void initState() {
    super.initState();
    unawaited(context.read<AccountCubit>().refresh());
    if (widget.homes && context.read<AccountCubit>().state.signedIn) {
      unawaited(context.read<HomesCubit>().load());
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final view = BlocConsumer<AccountCubit, AccountState>(
      listenWhen: (a, b) =>
          (b.sessionEnded && !a.sessionEnded) || a.signedIn != b.signedIn,
      listener: (context, s) {
        if (widget.homes) {
          final homes = context.read<HomesCubit>();
          s.signedIn ? unawaited(homes.load()) : homes.clear();
        }
        if (!s.sessionEnded) return;
        CsToast.show(context, l.accountSessionEnded);
        context.read<AccountCubit>().sessionEndedSeen();
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.accountTitle)),
        body: AnimatedSwitcher(
          duration: CsMotion.of(context, CsMotion.base),
          child: s.account == null
              ? AccountSignInOptions(
                  key: const Key('account.signedOut'),
                  state: s,
                )
              : _SignedIn(
                  key: const Key('account.signedIn'),
                  state: s,
                  account: s.account!,
                  homes: widget.homes,
                ),
        ),
      ),
    );
    return widget.homes ? HomesListener(child: view) : view;
  }
}

EdgeInsetsGeometry _padding(BuildContext context, {double top = CsSpace.s8}) =>
    CsLayout.inset(
      context,
      EdgeInsets.fromLTRB(CsSpace.screen, top, CsSpace.screen, CsSpace.s40),
    );

/// The ways to sign in (Apple, Google, an email code) under a headline:
/// Settings → Account, and Welcome → Restore with its own words.
class AccountSignInOptions extends StatelessWidget {
  const AccountSignInOptions({
    required this.state,
    this.title,
    this.helper,
    this.icon,
    this.emailRoute = AccountPaths.email,
    super.key,
  });

  final AccountState state;

  /// Defaults: "Your Camstead account" and its helper.
  final String? title;
  final String? helper;
  final IconData? icon;

  /// Where "Continue with email" goes (it pops true once signed in).
  final String emailRoute;

  Future<void> _run(
    BuildContext context,
    Future<SignInOutcome> Function() signIn,
  ) async {
    final l = context.l10n;
    final out = await signIn();
    if (!context.mounted) return;
    switch (out) {
      case SignedIn():
        CsToast.show(context, l.accountSignedIn, kind: CsToastKind.success);
      case SignInFailed(:final failure):
        showAccountFailure(context, failure);
      case SignInCancelled():
        break;
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AccountCubit>();
    final busy = state.busy != null;
    return ListView(
      key: const Key('account.list'),
      padding: _padding(context, top: CsSpace.s24),
      children: [
        CsEntrance(
          child: Column(
            children: [
              Container(
                width: 72,
                height: 72,
                decoration: BoxDecoration(
                  color: t.colors.primaryContainer,
                  shape: BoxShape.circle,
                ),
                child: Icon(
                  icon ?? CsIconsFill.userCircle,
                  size: 40,
                  color: t.colors.onPrimaryContainer,
                ),
              ),
              const SizedBox(height: CsSpace.s16),
              Text(
                title ?? l.accountHeadline,
                style: t.text.title,
                textAlign: TextAlign.center,
              ),
              const SizedBox(height: CsSpace.s4),
              Text(
                helper ?? l.accountHelper,
                style: t.text.body.copyWith(color: t.colors.inkMuted),
                textAlign: TextAlign.center,
              ),
            ],
          ),
        ),
        const SizedBox(height: CsSpace.s32),
        CsEntrance(
          index: 1,
          child: AnimatedSwitcher(
            duration: CsMotion.of(context, CsMotion.base),
            child: state.waitingInBrowser
                ? _BrowserWaitCard(
                    provider: state.busy!,
                    onCancel: cubit.cancelSignIn,
                  )
                : _buttons(context, cubit, busy),
          ),
        ),
        const SizedBox(height: CsSpace.s24),
        const LegalLinks(),
      ],
    );
  }

  Widget _buttons(BuildContext context, AccountCubit cubit, bool busy) {
    final l = context.l10n;
    return Column(
      key: const Key('account.buttons'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // Provider buttons keep the providers' own wording ("Continue
        // with Apple"), an exception to the two-word rule.
        if (state.appleAvailable) ...[
          CsButton.contrast(
            key: const Key('account.apple'),
            label: l.accountContinueApple,
            icon: CsIconsFill.appleLogo,
            maxLines: 2,
            loading: state.busy == SignInProvider.apple,
            onPressed: busy
                ? null
                : () => unawaited(_run(context, cubit.signInWithApple)),
          ),
          const SizedBox(height: CsSpace.s12),
        ],
        if (state.googleAvailable) ...[
          CsButton.secondary(
            key: const Key('account.google'),
            label: l.accountContinueGoogle,
            icon: CsIconsBold.googleLogo,
            maxLines: 2,
            loading: state.busy == SignInProvider.google,
            onPressed: busy
                ? null
                : () => unawaited(_run(context, cubit.signInWithGoogle)),
          ),
          const SizedBox(height: CsSpace.s12),
        ],
        CsButton.secondary(
          key: const Key('account.email'),
          label: l.accountContinueEmail,
          icon: CsIconsFill.envelopeSimple,
          maxLines: 2,
          onPressed: busy
              ? null
              : () => unawaited(context.push<bool>(emailRoute)),
        ),
      ],
    );
  }
}

/// "Finish in your browser" while Apple or Google waits on Camstead
/// cloud's page (a computer, ADR 0111), with Cancel.
class _BrowserWaitCard extends StatelessWidget {
  const _BrowserWaitCard({required this.provider, required this.onCancel});

  final SignInProvider provider;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('account.browserWait'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(CsIconsFill.browser, size: 28, color: t.colors.primary),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(l.accountBrowserWaitTitle, style: t.text.headline),
                    Text(
                      provider == SignInProvider.apple
                          ? l.accountBrowserWaitApple
                          : l.accountBrowserWaitGoogle,
                      style: t.text.caption,
                    ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s12),
          CsButton.secondary(
            key: const Key('account.browserCancel'),
            label: l.commonCancel,
            maxLines: 2,
            onPressed: onCancel,
          ),
        ],
      ),
    );
  }
}

/// "Continuing means you accept our terms." with Terms and Privacy.
class LegalLinks extends StatelessWidget {
  const LegalLinks({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      children: [
        Text(
          l.accountLegalNote,
          style: t.text.caption,
          textAlign: TextAlign.center,
        ),
        Wrap(
          alignment: WrapAlignment.center,
          children: [
            CsButton.ghost(
              key: const Key('account.terms'),
              label: l.accountTerms,
              onPressed: () => unawaited(Links.open(SiteLinks.terms)),
            ),
            CsButton.ghost(
              key: const Key('account.privacy'),
              label: l.accountPrivacy,
              onPressed: () => unawaited(Links.open(SiteLinks.privacy)),
            ),
          ],
        ),
      ],
    );
  }
}

class _SignedIn extends StatelessWidget {
  const _SignedIn({
    required this.state,
    required this.account,
    required this.homes,
    super.key,
  });

  final AccountState state;
  final Account account;

  /// Homes, requests and settings sync (Settings → Account).
  final bool homes;

  Future<void> _signOutDevice(BuildContext context, AccountDevice d) async {
    final l = context.l10n;
    final r = await context.read<AccountCubit>().signOutDevice(d.id);
    if (!context.mounted) return;
    switch (r) {
      case Ok():
        CsToast.show(context, l.accountDeviceSignedOut);
      case Err(:final failure):
        showAccountFailure(context, failure);
    }
  }

  Future<void> _signOut(BuildContext context) async {
    final l = context.l10n;
    await context.read<AccountCubit>().signOut();
    if (context.mounted) CsToast.show(context, l.accountSignedOut);
  }

  /// A plan bought through Stripe renews: deleting the account doesn't
  /// cancel it (ADR 0110), so the sheet says to cancel it first.
  static bool _stripeRenews() {
    if (!GetIt.I.isRegistered<PlansCubit>()) return false;
    final e = GetIt.I<PlansCubit>().state.shown;
    return e.store == PlanStore.stripe && e.isPaid && e.renews;
  }

  Future<void> _delete(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<AccountCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.accountDeleteTitle,
      helper: _stripeRenews() ? l.accountDeleteRenews : l.accountDeleteHelper,
      confirmLabel: l.accountDeleteConfirm,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('account.deleteConfirm'),
    );
    if (!ok || !context.mounted) return;
    final r = await cubit.deleteAccount();
    if (!context.mounted) return;
    switch (r) {
      case Ok():
        CsToast.show(context, l.accountDeleted, kind: CsToastKind.success);
      case Err(:final failure):
        showAccountFailure(context, failure);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final name = account.displayName ?? account.email ?? l.accountTitle;
    final initial = name.characters.first.toUpperCase();
    final provider = account.providers.firstOrNull;
    final devices = state.devices;
    final now = GetIt.I<AppClock>().now();
    final locale = Localizations.localeOf(context).toString();
    return ListView(
      key: const Key('account.list'),
      padding: _padding(context),
      children: [
        CsEntrance(
          child: CsCard(
            child: Row(
              children: [
                Container(
                  width: 52,
                  height: 52,
                  alignment: Alignment.center,
                  decoration: BoxDecoration(
                    color: t.colors.primaryContainer,
                    shape: BoxShape.circle,
                  ),
                  child: Text(
                    initial,
                    style: t.text.title.copyWith(
                      color: t.colors.onPrimaryContainer,
                    ),
                  ),
                ),
                const SizedBox(width: CsSpace.s16),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        name,
                        key: const Key('account.name'),
                        style: t.text.headline,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                      ),
                      if (account.displayName != null && account.email != null)
                        Text(
                          account.email!,
                          style: t.text.caption,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                        ),
                      if (provider != null)
                        Text(
                          l.accountSignedInWith(providerLabel(l, provider)),
                          style: t.text.caption,
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        const CsEntrance(
          index: 1,
          child: CsGroup(children: [PlanRow(rowKey: Key('account.plan'))]),
        ),
        if (homes) ...[
          const CsEntrance(index: 1, child: HomesSection()),
          const SizedBox(height: CsSpace.s16),
          const CsEntrance(index: 1, child: AccountHomesRows()),
        ],
        CsSectionHeader(title: l.accountDevices),
        CsEntrance(
          index: 1,
          child: switch (devices) {
            null when state.devicesFailed => CsFootnote(l.accountDevicesFailed),
            null => const CsGroup(children: [_DeviceSkeleton()]),
            _ => CsGroup(
              children: [
                for (final d in devices)
                  CsRow(
                    key: Key('account.device.${d.id}'),
                    icon: d.platform == null
                        ? CsIconsFill.deviceMobile
                        : deviceIcon(d.platform!),
                    title: d.deviceName ?? l.accountDeviceUnknown,
                    subtitle: d.current
                        ? l.commonThisDevice
                        : l.accountLastUsed(
                            timeAgo(l, d.lastUsedAt, now, locale),
                          ),
                    showChevron: false,
                    trailing: d.current
                        ? null
                        : CsButton.ghost(
                            key: Key('account.device.${d.id}.signOut'),
                            label: l.accountSignOut,
                            onPressed: () =>
                                unawaited(_signOutDevice(context, d)),
                          ),
                  ),
              ],
            ),
          },
        ),
        const SizedBox(height: CsSpace.s24),
        CsEntrance(
          index: 2,
          child: CsGroup(
            children: [
              CsRow(
                key: const Key('account.signOut'),
                icon: CsIconsBold.signOut,
                title: l.accountSignOut,
                showChevron: false,
                onTap: () => unawaited(_signOut(context)),
              ),
              CsRow(
                key: const Key('account.delete'),
                icon: CsIconsBold.trash,
                title: l.accountDelete,
                destructive: true,
                showChevron: false,
                trailing: state.deleting
                    ? SizedBox.square(
                        dimension: CsSpace.s20,
                        child: CircularProgressIndicator(
                          strokeWidth: 2.4,
                          color: t.colors.danger,
                        ),
                      )
                    : null,
                onTap: state.deleting
                    ? null
                    : () => unawaited(_delete(context)),
              ),
            ],
          ),
        ),
        CsFootnote(l.accountDeleteFootnote),
      ],
    );
  }
}

class _DeviceSkeleton extends StatelessWidget {
  const _DeviceSkeleton();

  @override
  Widget build(BuildContext context) => const Padding(
    padding: EdgeInsets.symmetric(
      horizontal: CsSpace.s16,
      vertical: CsSpace.s16,
    ),
    child: Row(
      children: [
        CsSkeleton(width: 24, height: 24, circle: true),
        SizedBox(width: CsSpace.s12),
        Expanded(child: CsSkeleton(height: 16)),
      ],
    ),
  );
}
