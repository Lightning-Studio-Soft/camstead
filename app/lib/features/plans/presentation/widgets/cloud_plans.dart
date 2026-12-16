import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/plans/domain/ai_plans.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_widgets.dart';
import 'package:camstead/features/plans/presentation/widgets/plans_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// The tabs of the plan picker: Free and the three cloud bundles.
enum PlanTab {
  free,
  unlimited30,
  unlimited180,
  ai,
  aiMax;

  CloudTier? get tier => switch (this) {
    free => null,
    unlimited30 => CloudTier.unlimited30,
    unlimited180 => CloudTier.unlimited180,
    ai => CloudTier.ai,
    aiMax => CloudTier.aiMax,
  };

  static PlanTab of(CloudTier? tier) => switch (tier) {
    null => unlimited30,
    CloudTier.unlimited30 => unlimited30,
    CloudTier.unlimited180 => unlimited180,
    CloudTier.ai => ai,
    CloudTier.aiMax => aiMax,
  };
}

/// The plan picker (ADR 0118 §8), as clear as Tapo's: tabs Free |
/// Unlimited 30 | Unlimited 180 | Cloud AI | Cloud AI Max, a ✓/✗ list, a monthly and a
/// yearly price card, and one big Subscribe button with its terms. It
/// opens on the account's bundle, else on Unlimited 30 (recommended).
///
/// Cloud AI (its tab and its ✓/✗ line) shows only when [aiOffered]: the
/// cloud has the Claude key and the owner's `ai/enabled` (ADR 0116), or
/// the account already holds it. Cloud AI Max (ADR 0123) also needs its
/// products from the store: nobody is offered a plan that isn't sold.
class CloudPlansPicker extends StatefulWidget {
  const CloudPlansPicker({
    required this.state,
    this.initial,
    this.aiOffered = false,
    super.key,
  });

  final PlansState state;

  /// The tab to open on (the account's bundle, else Unlimited 30).
  final PlanTab? initial;

  /// The cloud offers Cloud AI now (`GET /v1/ai` `available`).
  final bool aiOffered;

  @override
  State<CloudPlansPicker> createState() => _CloudPlansPickerState();
}

class _CloudPlansPickerState extends State<CloudPlansPicker> {
  final _tabs = ScrollController();

  /// Cloud AI only when offered, or when it's the account's bundle.
  bool get _ai => widget.aiOffered || (_held?.hasAi ?? false);

  bool get _max => _held == CloudTier.aiMax || (_ai && widget.state.sellsAiMax);

  CloudTier? get _held => widget.state.shown.paidCloud?.tier;

  List<PlanTab> get _shownTabs => [
    for (final t in PlanTab.values)
      if (switch (t) {
        PlanTab.ai => _ai,
        PlanTab.aiMax => _max,
        _ => true,
      })
        t,
  ];

  static String _label(AppLocalizations l, PlanTab tab) => switch (tab) {
    PlanTab.free => l.plansTabFree,
    PlanTab.unlimited30 => l.plansTabUnlimited30,
    PlanTab.unlimited180 => l.plansTabUnlimited180,
    PlanTab.ai => l.plansTabAi,
    PlanTab.aiMax => AiPlans.max.name,
  };

  @override
  void dispose() {
    _tabs.dispose();
    super.dispose();
  }

  /// Where [_reveal] last did its work.
  (PlanTab, double, double)? _revealed;

  /// Keeps the chosen tab in view when the row scrolls: when it or the row
  /// changes, never under a finger looking at the other tabs.
  void _reveal(double width, double viewport) {
    if (_revealed == (_tab, width, viewport)) return;
    _revealed = (_tab, width, viewport);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !_tabs.hasClients) return;
      final seg = width / _shownTabs.length;
      final target = (_shownTabs.indexOf(_tab) * seg - (viewport - seg) / 2)
          .clamp(0.0, _tabs.position.maxScrollExtent);
      if ((target - _tabs.offset).abs() > 1) _tabs.jumpTo(target);
    });
  }

  late PlanTab _tab = switch (widget.initial ??
      PlanTab.of(widget.state.shown.paidCloud?.tier)) {
    PlanTab.ai when !_ai => PlanTab.unlimited180,
    PlanTab.aiMax when !_max => _ai ? PlanTab.ai : PlanTab.unlimited180,
    final t => t,
  };
  late bool _yearly =
      widget.state.shown.productId?.endsWith('.yearly') ?? false;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // Every label at one size: too wide for the row, it scrolls.
        LayoutBuilder(
          builder: (context, box) {
            final width = math.max(
              box.maxWidth,
              CsSegmented.widthFor(context, [
                for (final t in _shownTabs) _label(l, t),
              ]),
            );
            if (width > box.maxWidth) _reveal(width, box.maxWidth);
            return SingleChildScrollView(
              controller: _tabs,
              scrollDirection: Axis.horizontal,
              child: SizedBox(
                width: width,
                child: CsSegmented<PlanTab>(
                  segments: [
                    for (final t in _shownTabs)
                      CsSegment(
                        value: t,
                        label: _label(l, t),
                        key: Key('plans.tab.${t.name}'),
                      ),
                  ],
                  selected: _tab,
                  onChanged: (t) => setState(() => _tab = t),
                ),
              ),
            );
          },
        ),
        const SizedBox(height: CsSpace.s16),
        AnimatedSwitcher(
          duration: CsMotion.of(context, CsMotion.fast),
          child: KeyedSubtree(
            key: ValueKey(_tab),
            child: switch (_tab.tier) {
              null => _FreeTab(ai: _ai),
              final tier => _BundleTab(
                state: widget.state,
                tier: tier,
                showAi: _ai,
                yearly: _yearly,
                onPeriod: (y) => setState(() => _yearly = y),
              ),
            },
          ),
        ),
      ],
    );
  }
}

/// One line of a plan's list: ✓ included, ✗ not (greyed).
class PlanCheck extends StatelessWidget {
  const PlanCheck(this.label, {required this.included, super.key});

  final String label;
  final bool included;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Semantics(
      label: label,
      checked: included,
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: CsSpace.s6),
        child: Row(
          children: [
            Icon(
              included ? CsIconsBold.check : CsIconsBold.x,
              size: 18,
              color: included ? t.colors.success : t.colors.inkMuted,
            ),
            const SizedBox(width: CsSpace.s12),
            Expanded(
              child: Text(
                label,
                style: t.text.label.copyWith(
                  color: included ? t.colors.ink : t.colors.inkMuted,
                  decoration: included ? null : TextDecoration.lineThrough,
                  decorationColor: t.colors.inkMuted,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// What everyone gets: proudly, with no button.
class _FreeTab extends StatelessWidget {
  const _FreeTab({required this.ai});

  /// Cloud AI is offered: its ✗ line shows.
  final bool ai;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('plans.free'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(l.plansFreeTitle, style: t.text.title),
          Text(l.plansFreeHelper, style: t.text.caption),
          const SizedBox(height: CsSpace.s12),
          for (final f in _freeChecks(l)) PlanCheck(f, included: true),
          PlanCheck(l.plansCheckCloud, included: false),
          if (ai) PlanCheck(l.plansCheckCloudAi, included: false),
        ],
      ),
    );
  }
}

List<String> _freeChecks(AppLocalizations l) => [
  l.plansCheckLive,
  l.plansCheckAlerts,
  l.plansCheckHub,
  l.plansCheckCameras,
  l.plansCheckLocalAi,
];

/// A bundle: its list, its two prices, and Subscribe.
class _BundleTab extends StatelessWidget {
  const _BundleTab({
    required this.state,
    required this.tier,
    required this.yearly,
    required this.onPeriod,
    required this.showAi,
  });

  final PlansState state;
  final CloudTier tier;

  /// Cloud AI is offered: its ✓/✗ line shows.
  final bool showAi;
  final bool yearly;
  final ValueChanged<bool> onPeriod;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<PlansCubit>();
    final e = state.shown;
    final monthlyId = PlanProducts.bundle(tier, yearly: false);
    final yearlyId = PlanProducts.bundle(tier, yearly: true);
    final monthly = state.products[monthlyId];
    final yearlyProduct = state.products[yearlyId];
    final id = yearly ? yearlyId : monthlyId;
    final chosen = yearly ? yearlyProduct : monthly;
    final save = _saving(monthly, yearlyProduct);
    final long = tier != CloudTier.unlimited30;
    final ai = tier.hasAi;
    final limits = AiPlans.of(tier);
    // A Plus-family plan the account pays for: this one switches it.
    final holds = e.isPaid && e.plan == Plan.plus;
    final current = holds && e.productId == id;
    final elsewhere = holds && state.renewsElsewhere != null;
    final busy = state.busy == id || state.checkout == id;
    return Column(
      key: Key('plans.bundle.${tier.name}'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsCard(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Wrap(
                spacing: CsSpace.s8,
                runSpacing: CsSpace.s4,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  Text(bundleName(l, tier), style: t.text.title),
                  if (tier == CloudTier.unlimited30)
                    PlanPill(l.plansRecommended),
                ],
              ),
              const SizedBox(height: CsSpace.s12),
              // What's free (the local AI too, ADR 0113) is one line here:
              // listed under a price, it read as paid (v1 final pass).
              PlanCheck(l.plansCheckFree, included: true),
              PlanCheck(l.plansCheckPlus, included: true),
              PlanCheck(l.plansCheckCloud, included: true),
              PlanCheck(l.plansCheck30, included: true),
              PlanCheck(l.plansCheck180, included: long),
              if (showAi) PlanCheck(l.plansCheckCloudAi, included: ai),
              // What sets the two apart, so only once both are sold.
              if (limits != null && state.sellsAiMax) ...[
                PlanCheck(
                  l.plansCheckAiEvents(limits.descriptionsPerDay),
                  included: true,
                ),
                PlanCheck(
                  l.plansCheckAiQuestions(limits.questionsPerDay),
                  included: true,
                ),
              ],
              const SizedBox(height: CsSpace.s4),
              Text(
                l.plansFairUse(formatGb(_capBytes(tier))),
                style: t.text.caption,
              ),
            ],
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        // Side by side; one above the other when large text needs it.
        LayoutBuilder(
          builder: (context, box) {
            final monthlyCard = _PriceCard(
              key: const Key('plans.price.monthly'),
              title: l.plansMonthly,
              price: monthly == null ? null : l.plansPerMonth(monthly.price),
              selected: !yearly,
              onTap: () => onPeriod(false),
            );
            final yearlyCard = _PriceCard(
              key: const Key('plans.price.yearly'),
              title: l.plansYearly,
              price: yearlyProduct == null
                  ? null
                  : l.plansPerYear(yearlyProduct.price),
              pill: save == null ? null : l.plansSave(save),
              selected: yearly,
              onTap: () => onPeriod(true),
            );
            final scale = MediaQuery.textScalerOf(context).scale(1);
            if (box.maxWidth / scale < _sideBySide) {
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  monthlyCard,
                  const SizedBox(height: CsSpace.s12),
                  yearlyCard,
                ],
              );
            }
            return Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(child: monthlyCard),
                const SizedBox(width: CsSpace.s12),
                Expanded(child: yearlyCard),
              ],
            );
          },
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('plans.subscribe'),
          label: current
              ? l.plansCurrent
              : holds
              ? l.plansSwitch
              : l.plansSubscribe,
          loading: busy,
          onPressed: chosen == null || current || elsewhere || state.buying
              ? null
              : () => unawaited(cubit.buy(id)),
        ),
        const SizedBox(height: CsSpace.s8),
        Text(
          chosen == null
              ? l.plansUnavailable
              : yearly
              ? l.plansBundleTermsYearly(chosen.price)
              : l.plansBundleTermsMonthly(chosen.price),
          textAlign: TextAlign.center,
          style: t.text.caption,
        ),
      ],
    );
  }

  /// The narrowest width, at 1x text, that fits both price cards.
  static const double _sideBySide = 300;

  /// What a year saves against twelve months, in whole per cent.
  static int? _saving(StoreProduct? monthly, StoreProduct? yearly) {
    if (monthly == null || yearly == null || monthly.rawPrice <= 0) {
      return null;
    }
    final pct = ((1 - yearly.rawPrice / (12 * monthly.rawPrice)) * 100).round();
    return pct > 0 ? pct : null;
  }

  /// The fair-use cap (contracts/plans.md → `cloud`).
  static int _capBytes(CloudTier tier) => switch (tier) {
    CloudTier.unlimited30 => 250 * PlanProducts.gb,
    CloudTier.unlimited180 ||
    CloudTier.ai ||
    CloudTier.aiMax => 600 * PlanProducts.gb,
  };
}

/// "Cloud Unlimited 30", "Cloud Unlimited 180", "Cloud AI".
String bundleName(AppLocalizations l, CloudTier tier) => switch (tier) {
  CloudTier.unlimited30 => l.plansBundleUnlimited30,
  CloudTier.unlimited180 => l.plansBundleUnlimited180,
  CloudTier.ai => l.plansBundleAi,
  CloudTier.aiMax => AiPlans.max.name,
};

/// A monthly or yearly price to pick.
class _PriceCard extends StatelessWidget {
  const _PriceCard({
    required this.title,
    required this.price,
    required this.selected,
    required this.onTap,
    this.pill,
    super.key,
  });

  final String title;
  final String? price;
  final String? pill;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Semantics(
      selected: selected,
      button: true,
      child: CsCard(
        onTap: onTap,
        color: selected ? t.colors.primaryContainer : null,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Wrap(
              spacing: CsSpace.s6,
              runSpacing: CsSpace.s4,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                Text(
                  title,
                  style: t.text.label.copyWith(
                    color: selected ? t.colors.onPrimaryContainer : null,
                  ),
                ),
                if (pill != null) PlanPill(pill!),
              ],
            ),
            const SizedBox(height: CsSpace.s4),
            Text(
              price ?? l.plansUnavailable,
              style: t.text.headline.copyWith(
                color: selected
                    ? t.colors.onPrimaryContainer
                    : price == null
                    ? t.colors.inkMuted
                    : t.colors.ink,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// The bundle's storage against its fair-use cap (`recording.storage`):
/// teal while there's room, amber from 80 %, red at the cap.
class CloudStorageCard extends StatelessWidget {
  const CloudStorageCard({required this.storage, super.key});

  final StorageUse storage;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final color = switch (storage.level) {
      StorageLevel.ok => t.colors.primary,
      StorageLevel.warn => t.colors.warning,
      StorageLevel.full => t.colors.danger,
    };
    final status = switch (storage.level) {
      _ when storage.thinnedAt != null => l.plansStorageThinned,
      StorageLevel.ok => l.plansStorageOk,
      StorageLevel.warn => l.plansStorageWarn,
      StorageLevel.full => l.plansStorageFull,
    };
    return CsCard(
      key: const Key('plans.storage'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: CsSpace.s8,
            children: [
              Text(l.plansStorageTitle, style: t.text.headline),
              Text(
                l.plansStorageUsed(
                  formatGb(storage.usedBytes),
                  formatGb(storage.capBytes),
                ),
                style: t.text.label,
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s8),
          ClipRRect(
            borderRadius: BorderRadius.circular(t.radii.button),
            child: TweenAnimationBuilder<double>(
              tween: Tween(end: storage.fraction),
              duration: CsMotion.of(context, CsMotion.slow),
              builder: (context, v, _) => LinearProgressIndicator(
                key: const Key('plans.storage.bar'),
                value: v,
                minHeight: CsSpace.s8,
                color: color,
                backgroundColor: t.colors.surface,
              ),
            ),
          ),
          const SizedBox(height: CsSpace.s8),
          Text(
            status,
            style: t.text.caption.copyWith(
              color: storage.level == StorageLevel.ok ? null : color,
            ),
          ),
        ],
      ),
    );
  }
}
