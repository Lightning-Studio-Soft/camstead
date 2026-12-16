import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/recording_examples.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_info.dart';
import 'package:camstead/features/plans/presentation/widgets/plans_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:intl/intl.dart';

/// A short label on a tinted pill ("1 month free", "Founder price").
class PlanPill extends StatelessWidget {
  const PlanPill(this.label, {super.key});

  final String label;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Container(
      padding: const EdgeInsets.symmetric(
        horizontal: CsSpace.s8,
        vertical: CsSpace.s2,
      ),
      decoration: BoxDecoration(
        color: t.colors.primaryContainer,
        borderRadius: t.radii.chipBr,
      ),
      child: Text(
        label,
        style: t.text.badge.copyWith(color: t.colors.onPrimaryContainer),
      ),
    );
  }
}

/// A small spinner where a button was, while its purchase is under way.
class PlanSpinner extends StatelessWidget {
  const PlanSpinner({super.key});

  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: CsSpace.s20,
    child: CircularProgressIndicator(
      strokeWidth: 2.4,
      color: context.cs.colors.primary,
    ),
  );
}

/// What the account has now: its plan, where it stands, and its relay.
class PlanStatusCard extends StatelessWidget {
  const PlanStatusCard({required this.state, super.key});

  final PlansState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final e = state.shown;
    final attention = planNeedsAttention(e);
    final paid = e.isPaid;
    return CsCard(
      key: const Key('plans.status'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 48,
                height: 48,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: paid ? t.colors.primary : t.colors.primaryContainer,
                  shape: BoxShape.circle,
                ),
                child: Icon(
                  paid ? CsIconsFill.crown : CsIconsFill.crownSimple,
                  size: 26,
                  color: paid
                      ? t.colors.onPrimary
                      : t.colors.onPrimaryContainer,
                ),
              ),
              const SizedBox(width: CsSpace.s16),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      e.plan == Plan.free ? l.plansFreePlan : planName(l, e),
                      key: const Key('plans.planName'),
                      style: t.text.headline,
                    ),
                    Text(
                      planStateLine(context, e),
                      key: const Key('plans.planState'),
                      style: t.text.body.copyWith(
                        color: attention ? t.colors.warning : t.colors.inkMuted,
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s12),
          Divider(height: 1, color: t.colors.line),
          const SizedBox(height: CsSpace.s12),
          _RelayLine(
            icon: CsIconsFill.arrowsDownUp,
            text: l.plansRelayMonthly(formatGb(e.relay.monthlyBytes)),
          ),
          if (e.relay.extraBytes > 0)
            _RelayLine(
              icon: CsIconsFill.plusCircle,
              text: l.plansRelayExtra(formatGb(e.relay.extraBytes)),
            ),
          if (e.relay.topupBytes > 0)
            _RelayLine(
              icon: CsIconsFill.lightning,
              text: l.plansRelayTopups(formatGb(e.relay.topupBytes)),
            ),
          if (state.entitlementsFailed) ...[
            const SizedBox(height: CsSpace.s8),
            Text(
              l.plansLoadFailed,
              style: t.text.caption.copyWith(color: t.colors.warning),
            ),
          ],
        ],
      ),
    );
  }
}

class _RelayLine extends StatelessWidget {
  const _RelayLine({required this.icon, required this.text});

  final IconData icon;
  final String text;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: CsSpace.s2),
      child: Row(
        children: [
          Icon(icon, size: 18, color: t.colors.primary),
          const SizedBox(width: CsSpace.s8),
          Expanded(child: Text(text, style: t.text.label)),
        ],
      ),
    );
  }
}

/// "Finish in your browser" while Stripe Checkout is open (a computer, ADR
/// 0110): Refresh asks the cloud now, Cancel stops waiting. It also
/// refreshes by itself when the app comes back.
class CheckoutWaitCard extends StatelessWidget {
  const CheckoutWaitCard({
    required this.refreshing,
    required this.onRefresh,
    required this.onCancel,
    super.key,
  });

  final bool refreshing;
  final VoidCallback onRefresh;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('plans.checkout'),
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
                    Text(l.plansStripeWaitTitle, style: t.text.headline),
                    Text(l.plansStripeWaitHelper, style: t.text.caption),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s12),
          // Side by side while both labels fit on one line; with large
          // text they stack, so no word breaks in two.
          LayoutBuilder(
            builder: (context, box) {
              final refresh = CsButton.secondary(
                key: const Key('plans.checkout.refresh'),
                label: l.plansRefresh,
                icon: CsIconsBold.arrowClockwise,
                size: CsButtonSize.compact,
                maxLines: 2,
                loading: refreshing,
                onPressed: refreshing ? null : onRefresh,
              );
              final cancel = CsButton.ghost(
                key: const Key('plans.checkout.cancel'),
                label: l.commonCancel,
                expand: true,
                maxLines: 2,
                onPressed: onCancel,
              );
              final half = (box.maxWidth - CsSpace.s8) / 2;
              final fits =
                  CsButton.oneLineWidth(
                        context,
                        l.plansRefresh,
                        icon: CsIconsBold.arrowClockwise,
                        size: CsButtonSize.compact,
                      ) <=
                      half &&
                  CsButton.oneLineWidth(
                        context,
                        l.commonCancel,
                        size: CsButtonSize.compact,
                      ) <=
                      half;
              if (!fits) {
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    refresh,
                    const SizedBox(height: CsSpace.s8),
                    cancel,
                  ],
                );
              }
              return Row(
                children: [
                  Expanded(child: refresh),
                  const SizedBox(width: CsSpace.s8),
                  Expanded(child: cancel),
                ],
              );
            },
          ),
        ],
      ),
    );
  }
}

/// One plan to buy: its name, price, a pill and its button.
class PlanCard extends StatelessWidget {
  const PlanCard({
    required this.title,
    required this.price,
    required this.action,
    required this.onBuy,
    this.helper,
    this.pill,
    this.busy = false,
    this.current = false,
    super.key,
  });

  final String title;

  /// "$2.49 a month"; null when this store doesn't sell it.
  final String? price;
  final String? helper;
  final String? pill;

  /// The button's label ("Try free", "Subscribe", "Buy").
  final String action;
  final VoidCallback? onBuy;
  final bool busy;
  final bool current;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final sold = price != null;
    return CsCard(
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: CsSpace.s8,
                  runSpacing: CsSpace.s4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(title, style: t.text.headline),
                    if (pill != null) PlanPill(pill!),
                  ],
                ),
                const SizedBox(height: CsSpace.s2),
                Text(
                  price ?? l.plansUnavailable,
                  style: t.text.body.copyWith(
                    color: sold ? t.colors.ink : t.colors.inkMuted,
                  ),
                ),
                if (helper != null) Text(helper!, style: t.text.caption),
              ],
            ),
          ),
          const SizedBox(width: CsSpace.s12),
          if (busy)
            const PlanSpinner()
          else if (current)
            PlanPill(l.plansCurrent)
          else
            CsButton(
              label: action,
              expand: false,
              size: CsButtonSize.compact,
              onPressed: sold ? onBuy : null,
            ),
        ],
      ),
    );
  }
}

/// What Plus and Lifetime Plus add, as checked lines.
class PlusFeatures extends StatelessWidget {
  const PlusFeatures({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      flat: true,
      padding: const EdgeInsets.fromLTRB(
        CsSpace.card,
        CsSpace.s4,
        CsSpace.s4,
        CsSpace.s4,
      ),
      child: Column(
        children: [
          // Each line says what it is behind its info button.
          for (final (f, topic) in [
            (l.plansFeatureRelay, PlanInfo.relay),
            (l.plansFeatureBackup, PlanInfo.backup),
            (l.plansFeatureSync, PlanInfo.sync),
            (l.plansFeatureHistory, PlanInfo.history),
          ])
            Row(
              children: [
                Icon(CsIconsBold.check, size: 18, color: t.colors.success),
                const SizedBox(width: CsSpace.s8),
                Expanded(child: Text(f, style: t.text.label)),
                IconButton(
                  key: Key('plans.info.${topic.name}'),
                  tooltip: l.plansInfo,
                  icon: Icon(CsIcons.info, color: t.colors.inkMuted),
                  onPressed: () => showPlanInfo(context, topic),
                ),
              ],
            ),
        ],
      ),
    );
  }
}

/// Cloud recording on Plans: what a typical camera costs a month at the
/// store's price (USD from the tier when the store hasn't answered), and
/// Set up.
class RecordingPrices extends StatelessWidget {
  const RecordingPrices({
    required this.products,
    required this.onSetUp,
    this.phoneOnly = false,
    super.key,
  });

  final Map<String, StoreProduct> products;
  final VoidCallback onSetUp;

  /// No hub at home: the camera uploads itself (ADR 0034).
  final bool phoneOnly;

  String _price(RecordingExample e) {
    final cents = exampleTierCents(e);
    return products[recordingProductId(cents)]?.price ??
        NumberFormat.simpleCurrency(name: 'USD').format(cents / 100);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      flat: true,
      padding: const EdgeInsets.all(CsSpace.card),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(l.plansRecordingHelper, style: t.text.label),
          const SizedBox(height: CsSpace.s8),
          for (final (e, label) in [
            (RecordingExample.events7, l.plansRecordingEvents7),
            (RecordingExample.continuous7, l.plansRecordingContinuous7),
            (RecordingExample.hd30, l.plansRecordingHd30),
          ])
            Padding(
              padding: const EdgeInsets.symmetric(vertical: CsSpace.s4),
              child: Row(
                children: [
                  Expanded(child: Text(label, style: t.text.body)),
                  Text(
                    l.plansPerMonth(_price(e)),
                    key: Key('plans.recording.${e.name}'),
                    style: t.text.label,
                  ),
                ],
              ),
            ),
          const SizedBox(height: CsSpace.s8),
          Text(
            l.plansRecordingTypical,
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
          if (phoneOnly) ...[
            const SizedBox(height: CsSpace.s8),
            Row(
              children: [
                Icon(
                  CsIconsFill.cloudArrowUp,
                  size: 16,
                  color: t.colors.primary,
                ),
                const SizedBox(width: CsSpace.s4),
                Text(l.cloudRecordingSelfUploading, style: t.text.caption),
              ],
            ),
          ],
          const SizedBox(height: CsSpace.s12),
          CsButton.secondary(
            key: const Key('plans.recording.setUp'),
            label: l.plansRecordingSetUp,
            onPressed: onSetUp,
          ),
        ],
      ),
    );
  }
}
