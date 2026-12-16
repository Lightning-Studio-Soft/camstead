import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_routes.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_info.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_widgets.dart';
import 'package:camstead/features/plans/presentation/widgets/plans_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Settings → Plus: the account's plan (as the cloud says), the plan
/// picker (Free and the cloud bundles, ADR 0118), then under "More plans"
/// Plus and Lifetime Plus, per-camera recording, Extra relay and top-ups,
/// restoring, and what happens when a plan ends. On a computer (ADR 0110) it buys through Stripe Checkout in
/// the browser, Restore is Refresh, and Manage opens Stripe's portal.
class PlusScreen extends StatelessWidget {
  const PlusScreen({this.initial, super.key});

  /// The plan tab to open on, else the account's.
  final PlanTab? initial;

  @override
  Widget build(BuildContext context) {
    final view = BlocProvider.value(
      value: GetIt.I<PlansCubit>(),
      child: PlusView(initial: initial),
    );
    // A bundle records the hub's cameras once it's linked: the screen
    // offers that for the hub in use.
    final hub = GetIt.I.isRegistered<HubSessions>()
        ? GetIt.I<HubSessions>().active
        : null;
    return hub == null ? view : HubLinkScope(hub: hub, child: view);
  }
}

/// The screen under a [PlansCubit] from the context.
@visibleForTesting
class PlusView extends StatefulWidget {
  const PlusView({this.initial, super.key});

  /// The plan tab to open on, else the account's.
  final PlanTab? initial;

  /// Two columns: a window from 840 wide (1200 at 2× text), as
  /// `CsListDetail` (ADR 0108).
  static bool twoColumns(BuildContext context) {
    final width = MediaQuery.sizeOf(context).width;
    final bigText = MediaQuery.textScalerOf(context).scale(16) / 16 >= 2;
    return width >= (bigText ? CsLayout.large : CsLayout.expanded);
  }

  /// The widest the two columns get together.
  static const maxTwoColumns = 1080.0;

  @override
  State<PlusView> createState() => _PlusViewState();
}

class _PlusViewState extends State<PlusView> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    final cubit = context.read<PlansCubit>();
    unawaited(cubit.load());
    // Whether the cloud offers Cloud AI now: the owner may have switched it
    // since launch (ADR 0116).
    _refreshAiOffer();
    // A renewal, a refund or a store purchase while away: ask again. On a
    // computer this is the window coming forward.
    _lifecycle = AppLifecycleListener(
      onResume: () {
        unawaited(cubit.load());
        _refreshAiOffer();
      },
    );
  }

  void _refreshAiOffer() {
    if (GetIt.I.isRegistered<AiOffer>()) {
      unawaited(GetIt.I<AiOffer>().refresh());
    }
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  /// ⌘R or Ctrl+R refreshes on a computer.
  Map<ShortcutActivator, VoidCallback> _keys(PlansCubit cubit) => {
    for (final meta in [false, true])
      SingleActivator(
        LogicalKeyboardKey.keyR,
        control: !meta,
        meta: meta,
      ): () =>
          unawaited(cubit.refresh()),
  };

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<PlansCubit>();
    return BlocConsumer<PlansCubit, PlansState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        // A bundle just bought: link the hub now, or it records nothing.
        if (showPlansEffect(context, s) &&
            s.effect == PlansEffect.purchased &&
            s.shown.paidCloud != null) {
          unawaited(ensureHubLinked(context));
        }
      },
      builder: (context, s) {
        final two = PlusView.twoColumns(context);
        final plan = [
          CsEntrance(child: PlanStatusCard(state: s)),
          if (s.checkout != null) ...[
            const SizedBox(height: CsSpace.s12),
            CheckoutWaitCard(
              refreshing: s.refreshing,
              onRefresh: () => unawaited(cubit.refresh()),
              onCancel: cubit.cancelCheckout,
            ),
          ],
          if (!s.signedIn) ...[
            const SizedBox(height: CsSpace.s12),
            const CsEntrance(index: 1, child: _SignInCard()),
          ],
          if (s.shown.paidCloud case final cloud?) ...[
            const SizedBox(height: CsSpace.s12),
            const HubLinkCard(),
            CsEntrance(index: 1, child: _BundleNow(tier: cloud.tier)),
          ],
          if (s.shown.paidCloud != null && s.shown.storage != null) ...[
            const SizedBox(height: CsSpace.s12),
            CsEntrance(
              index: 1,
              child: CloudStorageCard(storage: s.shown.storage!),
            ),
          ],
          CsSectionHeader(title: l.plansChoose),
          CsEntrance(
            index: 1,
            child: _Picker(state: s, initial: widget.initial),
          ),
        ];
        final more = [
          Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: Text(
              l.plansMorePlans,
              key: const Key('plans.more'),
              style: context.cs.text.title,
            ),
          ),
          if (s.shown.plan != Plan.lifetime || !s.shown.isPaid) ...[
            CsSectionHeader(title: l.plansSectionPlus),
            CsEntrance(index: 2, child: _PlusPlans(state: s)),
          ],
          // Cloud recording: what a typical camera costs, and Set up (a
          // hub at home records; Phone only says so).
          CsSectionHeader(
            title: l.cloudRecordingTitle,
            actionLabel: l.plansInfo,
            actionKey: const Key('plans.recording.info'),
            onAction: () => showPlanInfo(context, PlanInfo.recording),
          ),
          CsEntrance(
            index: 2,
            child: RecordingPrices(
              products: s.products,
              phoneOnly: phoneOnlyActive(),
              // In Phone only too: cameras that can upload themselves (ADR
              // 0034); the overview says which need a hub.
              onSetUp: () =>
                  unawaited(context.push(CloudRecordingPaths.overview)),
            ),
          ),
          CsSectionHeader(
            title: l.plansSectionRelay,
            actionLabel: l.plansInfo,
            actionKey: const Key('plans.relay.info'),
            onAction: () => showPlanInfo(context, PlanInfo.relay),
          ),
          CsEntrance(index: 3, child: RelayOptions(state: s)),
          const SizedBox(height: CsSpace.s24),
          _PlanActions(state: s),
          CsFootnote(plansManageText(l, s)),
          CsSectionHeader(title: l.plansEndsTitle),
          const CsEntrance(index: 4, child: _WhenItEnds()),
        ];
        final padding = CsLayout.inset(
          context,
          const EdgeInsets.fromLTRB(
            CsSpace.screen,
            CsSpace.s8,
            CsSpace.screen,
            CsSpace.s40,
          ),
          max: two ? PlusView.maxTwoColumns : CsLayout.maxContent,
        );
        final Widget body = two
            ? SingleChildScrollView(
                key: const Key('plans.list'),
                padding: padding,
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: plan,
                      ),
                    ),
                    const SizedBox(width: CsSpace.s24),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: more,
                      ),
                    ),
                  ],
                ),
              )
            : ListView(
                key: const Key('plans.list'),
                padding: padding,
                children: [...plan, ...more],
              );
        return Scaffold(
          appBar: CsAppBar(title: Text(l.plansTitle)),
          body: s.stripe
              ? CsPageKeys(bindings: _keys(cubit), child: body)
              : body,
        );
      },
    );
  }
}

/// Restore purchases on a phone; Manage (Stripe's portal) and Refresh on
/// a computer.
class _PlanActions extends StatelessWidget {
  const _PlanActions({required this.state});

  final PlansState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<PlansCubit>();
    final s = state;
    if (!s.stripe) {
      return CsButton.secondary(
        key: const Key('plans.restore'),
        label: l.plansRestore,
        icon: CsIconsBold.arrowCounterClockwise,
        maxLines: 2,
        loading: s.restoring,
        onPressed: s.restoring || s.busy != null
            ? null
            : () => unawaited(cubit.restore()),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (s.canManage) ...[
          CsButton.secondary(
            key: const Key('plans.manage'),
            label: l.plansStripeManage,
            icon: CsIconsBold.creditCard,
            maxLines: 2,
            loading: s.portalOpening,
            onPressed: s.portalOpening ? null : () => unawaited(cubit.manage()),
          ),
          const SizedBox(height: CsSpace.s12),
        ],
        CsButton.secondary(
          key: const Key('plans.refresh'),
          label: l.plansRefresh,
          icon: CsIconsBold.arrowClockwise,
          maxLines: 2,
          loading: s.refreshing,
          onPressed: s.refreshing || s.busy != null
              ? null
              : () => unawaited(cubit.refresh()),
        ),
      ],
    );
  }
}

class _SignInCard extends StatelessWidget {
  const _SignInCard();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(l.plansSignInTitle, style: t.text.headline),
                Text(l.plansSignInHelper, style: t.text.caption),
              ],
            ),
          ),
          const SizedBox(width: CsSpace.s12),
          CsButton(
            key: const Key('plans.signIn'),
            label: l.plansSignIn,
            expand: false,
            size: CsButtonSize.compact,
            onPressed: () => unawaited(context.push(AccountPaths.account)),
          ),
        ],
      ),
    );
  }
}

/// Plus monthly and yearly, Lifetime Plus (Founder price while it lasts),
/// and what they add.
class _PlusPlans extends StatelessWidget {
  const _PlusPlans({required this.state});

  final PlansState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<PlansCubit>();
    final e = state.shown;
    final plusNow = e.plan == Plan.plus && e.isPaid;
    final monthly = state.products[PlanProducts.plusMonthly];
    final yearly = state.products[PlanProducts.plusYearly];
    final lifetime = state.products[state.lifetimeId];
    final founder = state.offer.founder;
    final trial = (monthly?.freeTrial ?? false) && !plusNow;
    // Plus renews in another store: switching here would pay twice, or be
    // refused (`plan_elsewhere`). The footnote says where to change it.
    final elsewhere = state.renewsElsewhere != null;
    // The card of the Plus the account has (the cloud's `productId`); the
    // other one switches. An older cloud doesn't say: both switch.
    bool current(String id) => plusNow && e.productId == id;
    bool busy(String id) => state.busy == id || state.checkout == id;
    VoidCallback? buy(String id) => state.buying || (plusNow && elsewhere)
        ? null
        : () => unawaited(cubit.buy(id));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        PlanCard(
          key: const Key('plans.monthly'),
          title: l.plansMonthly,
          price: monthly == null ? null : l.plansPerMonth(monthly.price),
          pill: trial ? l.plansFreeMonth : null,
          action: plusNow
              ? l.plansSwitch
              : trial
              ? l.plansTryFree
              : l.plansSubscribe,
          current: current(PlanProducts.plusMonthly),
          busy: busy(PlanProducts.plusMonthly),
          onBuy: buy(PlanProducts.plusMonthly),
        ),
        const SizedBox(height: CsSpace.s12),
        PlanCard(
          key: const Key('plans.yearly'),
          title: l.plansYearly,
          price: yearly == null ? null : l.plansPerYear(yearly.price),
          action: plusNow ? l.plansSwitch : l.plansSubscribe,
          current: current(PlanProducts.plusYearly),
          busy: busy(PlanProducts.plusYearly),
          onBuy: buy(PlanProducts.plusYearly),
        ),
        const SizedBox(height: CsSpace.s12),
        PlanCard(
          key: const Key('plans.lifetime'),
          title: l.plansLifetime,
          price: lifetime == null ? null : l.plansOnce(lifetime.price),
          pill: founder == null ? null : l.plansFounder,
          helper: switch (founder) {
            null => l.plansLifetimeHelper,
            FounderOffer(:final endsAt?, :final left) => l.plansFounderLeft(
              left,
              founderDate(context, endsAt),
            ),
            _ => l.plansFounderFirst,
          },
          action: l.plansBuy,
          busy: busy(state.lifetimeId),
          onBuy: state.buying
              ? null
              : () => unawaited(cubit.buy(state.lifetimeId)),
        ),
        CsFootnote(
          l.plansLifetimeTerms,
          key: const Key('plans.lifetime.terms'),
        ),
        const SizedBox(height: CsSpace.s12),
        const PlusFeatures(),
      ],
    );
  }
}

/// Extra relay sizes and the top-up: rows that buy on tap.
class RelayOptions extends StatelessWidget {
  const RelayOptions({required this.state, this.extras, super.key});

  final PlansState state;

  /// The Extra relay sizes to offer (all of them by default).
  final List<String>? extras;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final cubit = context.read<PlansCubit>();
    final topup = state.products[PlanProducts.topup10];
    final left = state.shown.relay.topupBytes;
    Widget? trailing(String id, {bool current = false}) =>
        state.busy == id || state.checkout == id
        ? const PlanSpinner()
        : current
        ? Icon(CsIconsFill.checkCircle, color: t.colors.primary)
        : null;
    return CsGroup(
      children: [
        CsRow(
          key: const Key('plans.topup'),
          icon: CsIconsFill.lightning,
          title: l.plansTopup(formatGb(PlanProducts.topupBytes)),
          subtitle: left > 0
              ? l.plansTopupLeft(formatGb(left))
              : l.plansTopupHelper,
          value: topup?.price ?? l.plansUnavailable,
          trailing: trailing(PlanProducts.topup10),
          showChevron: false,
          onTap: topup == null || state.buying
              ? null
              : () => unawaited(cubit.buy(PlanProducts.topup10)),
        ),
        for (final id in extras ?? PlanProducts.extras)
          Builder(
            builder: (context) {
              final p = state.products[id];
              final current = state.currentExtra == id;
              return CsRow(
                key: Key(
                  'plans.extra.${PlanProducts.extraBytes(id) ~/ PlanProducts.gb}',
                ),
                icon: CsIconsFill.plusCircle,
                title: l.plansExtra(formatGb(PlanProducts.extraBytes(id))),
                subtitle: l.plansExtraHelper,
                value: p == null
                    ? l.plansUnavailable
                    : l.plansPerMonth(p.price),
                trailing: trailing(id, current: current),
                showChevron: false,
                onTap: p == null || current || state.buying
                    ? null
                    : () => unawaited(cubit.buy(id)),
              );
            },
          ),
      ],
    );
  }
}

class _WhenItEnds extends StatelessWidget {
  const _WhenItEnds();

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        CsRow(
          icon: CsIconsFill.arrowsDownUp,
          title: l.plansEndsRelay,
          showChevron: false,
        ),
        CsRow(
          icon: CsIconsFill.archive,
          title: l.plansEndsBackups,
          showChevron: false,
        ),
        CsRow(
          icon: CsIconsFill.shieldCheck,
          title: l.plansEndsLocal,
          showChevron: false,
        ),
      ],
    );
  }
}

/// The plan picker, with Cloud AI only while the cloud offers it.
class _Picker extends StatelessWidget {
  const _Picker({required this.state, this.initial});

  final PlansState state;
  final PlanTab? initial;

  @override
  Widget build(BuildContext context) {
    if (!GetIt.I.isRegistered<AiOffer>()) {
      return CloudPlansPicker(state: state, initial: initial);
    }
    final offer = GetIt.I<AiOffer>();
    return ListenableBuilder(
      listenable: offer,
      builder: (context, _) => CloudPlansPicker(
        state: state,
        initial: initial,
        aiOffered: offer.offered,
      ),
    );
  }
}

/// A cloud bundle held: what it does now, and the pages that show it
/// (without it, a person who bought Cloud AI couldn't tell).
class _BundleNow extends StatelessWidget {
  const _BundleNow({required this.tier});

  final CloudTier tier;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      key: const Key('plans.now'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSectionHeader(title: l.plansNowTitle),
        CsGroup(
          children: [
            CsRow(
              key: const Key('plans.now.recording'),
              icon: CsIconsFill.cloudArrowUp,
              title: l.cloudRecordingTitle,
              subtitle: tier == CloudTier.unlimited30
                  ? l.plansNowRecording30
                  : l.plansNowRecording180,
              onTap: () =>
                  unawaited(context.push(CloudRecordingPaths.overview)),
            ),
            if (tier.hasAi)
              CsRow(
                key: const Key('plans.now.ai'),
                icon: CsIconsFill.sparkle,
                title: l.cloudAiTitle,
                subtitle: l.plansNowAi,
                onTap: () => unawaited(context.push(CloudAiPaths.settings)),
              ),
          ],
        ),
      ],
    );
  }
}
