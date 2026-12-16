import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// An account's plan (`contracts/plans.md`, ADR 0016).
enum Plan {
  free,
  plus,

  /// Lifetime Plus.
  lifetime;

  static Plan parse(String? s) => switch (s) {
    'plus' => plus,
    'lifetime' => lifetime,
    _ => free,
  };
}

enum PlanState {
  active,

  /// Plus's free month.
  trial,

  /// A renewal failed; the store retries and the plan still works.
  grace,

  /// The store stopped retrying; the plan works like free until paid.
  hold,
  expired,
  refunded;

  static PlanState parse(String? s) =>
      PlanState.values.where((v) => v.name == s).firstOrNull ?? active;
}

/// Where the plan was bought (`contracts/plans.md`). A store this app
/// doesn't know parses as null; the plan still shows.
enum PlanStore {
  apple,
  google,

  /// Stripe Checkout, from the desktop app or the website (ADR 0110).
  stripe;

  static PlanStore? parse(String? s) =>
      PlanStore.values.where((v) => v.name == s).firstOrNull;
}

/// Relay bytes (1 GB = 10⁹, as the relay counts).
class RelayEntitlement extends Equatable {
  const RelayEntitlement({
    required this.monthlyBytes,
    this.extraBytes = 0,
    this.topupBytes = 0,
  });

  factory RelayEntitlement.fromJson(Map<String, dynamic> j) => RelayEntitlement(
    monthlyBytes: (j['monthlyBytes'] as num).toInt(),
    extraBytes: (j['extraBytes'] as num? ?? 0).toInt(),
    topupBytes: (j['topupBytes'] as num? ?? 0).toInt(),
  );

  /// The plan's monthly relay, reset each calendar month (UTC).
  final int monthlyBytes;

  /// Extra relay added each month.
  final int extraBytes;

  /// Top-ups left: they never expire.
  final int topupBytes;

  @override
  List<Object?> get props => [monthlyBytes, extraBytes, topupBytes];
}

/// Free keeps the last day of alert history (ADR 0016, amendment
/// 2026-12-04).
const freeAlertHistoryDays = 1;

/// Plus keeps 30 days.
const plusAlertHistoryDays = 30;

class PlanFeatures extends Equatable {
  const PlanFeatures({
    this.hubBackup = false,
    this.settingsSync = false,
    this.alertHistoryDays = freeAlertHistoryDays,
    this.higherAlertLimits = false,
    this.ai = false,
    this.aiEventsPerDay = 0,
    this.aiQuestionsPerDay = 0,
  });

  factory PlanFeatures.fromJson(Map<String, dynamic> j) => PlanFeatures(
    hubBackup: j['hubBackup'] as bool? ?? false,
    settingsSync: j['settingsSync'] as bool? ?? false,
    alertHistoryDays: (j['alertHistoryDays'] as num? ?? freeAlertHistoryDays)
        .toInt(),
    higherAlertLimits: j['higherAlertLimits'] as bool? ?? false,
    ai: j['ai'] as bool? ?? false,
    aiEventsPerDay: (j['aiEventsPerDay'] as num? ?? 0).toInt(),
    // Left out by a cloud from before 2026-12-15: 50 with Cloud AI.
    aiQuestionsPerDay:
        (j['aiQuestionsPerDay'] as num? ?? (j['ai'] == true ? 50 : 0)).toInt(),
  );

  final bool hubBackup;
  final bool settingsSync;
  final int alertHistoryDays;
  final bool higherAlertLimits;

  /// Cloud AI (ADR 0118); left out by the cloud when off.
  final bool ai;

  /// Events a day the cloud describes (0 without [ai]).
  final int aiEventsPerDay;

  /// Questions a day for Ask (0 without [ai]).
  final int aiQuestionsPerDay;

  @override
  List<Object?> get props => [
    hubBackup,
    settingsSync,
    alertHistoryDays,
    higherAlertLimits,
    ai,
    aiEventsPerDay,
    aiQuestionsPerDay,
  ];
}

/// A cloud bundle (ADR 0118). Higher tiers include lower ones.
enum CloudTier {
  unlimited30,
  unlimited180,
  ai,

  /// Cloud AI Max (ADR 0123): on the wire it's `ai` with `max: true`, so an
  /// app from before it shows Cloud AI.
  aiMax;

  bool get hasAi => this == ai || this == aiMax;

  static CloudTier? parse(String? s, {bool max = false}) => switch (s) {
    'unlimited30' => unlimited30,
    'unlimited180' => unlimited180,
    'ai' => max ? aiMax : ai,
    _ => null,
  };
}

/// `cloud` in the entitlements: the paid bundle's terms.
class CloudPlan extends Equatable {
  const CloudPlan({
    required this.tier,
    required this.retentionDays,
    required this.mainRetentionDays,
    required this.capBytes,
  });

  static CloudPlan? fromJson(Object? v) {
    if (v is! Map) return null;
    final j = asJson(v);
    final tier = CloudTier.parse(
      j['tier'] as String?,
      max: j['max'] as bool? ?? false,
    );
    if (tier == null) return null;
    return CloudPlan(
      tier: tier,
      retentionDays: asInt(j['retentionDays']),
      mainRetentionDays: asInt(j['mainRetentionDays']),
      capBytes: asInt(j['capBytes']),
    );
  }

  final CloudTier tier;
  final int retentionDays;
  final int mainRetentionDays;

  /// The fair-use cap.
  final int capBytes;

  @override
  List<Object?> get props => [tier, retentionDays, mainRetentionDays, capBytes];
}

/// A feature a screen can ask for ([Entitlements.allows]).
enum PlanFeature {
  hubBackup,
  settingsSync,
  alertHistory,
  higherAlertLimits,
  ai,
}

/// Where a cloud bundle's storage stands against its fair-use cap (ADR
/// 0118): `ok` under 80 %, `warn` from 80 %, `full` at the cap (the sub
/// stream only until under 90 %).
enum StorageLevel {
  ok,
  warn,
  full;

  static StorageLevel parse(String? s) =>
      values.where((v) => v.name == s).firstOrNull ?? ok;
}

/// `recording.storage`: the bundle's bytes against its cap.
class StorageUse extends Equatable {
  const StorageUse({
    required this.usedBytes,
    required this.capBytes,
    this.level = StorageLevel.ok,
    this.measuredAt,
    this.thinnedAt,
  });

  factory StorageUse.fromJson(Json j) => StorageUse(
    usedBytes: asInt(j['usedBytes']),
    capBytes: asInt(j['capBytes']),
    level: StorageLevel.parse(j['level'] as String?),
    measuredAt: parseTimeOrNull(j['measuredAt']),
    thinnedAt: parseTimeOrNull(j['thinnedAt']),
  );

  final int usedBytes;
  final int capBytes;
  final StorageLevel level;

  /// When the daily sweep last measured it.
  final DateTime? measuredAt;

  /// When the sweep last deleted the oldest days (past 120 %).
  final DateTime? thinnedAt;

  /// Used of the cap, 0 to 1.
  double get fraction =>
      capBytes <= 0 ? 0 : (usedBytes / capBytes).clamp(0, 1).toDouble();

  Json toJson() => {
    'usedBytes': usedBytes,
    'capBytes': capBytes,
    'level': level.name,
    'measuredAt': formatTimeOrNull(measuredAt),
    if (thinnedAt != null) 'thinnedAt': formatTimeOrNull(thinnedAt),
  };

  @override
  List<Object?> get props => [
    usedBytes,
    capBytes,
    level,
    measuredAt,
    thinnedAt,
  ];
}

/// What an account's plan gives it (`GET /v1/me/entitlements`). The cloud
/// decides every number; the app only shows them.
class Entitlements extends Equatable {
  const Entitlements({
    required this.plan,
    required this.state,
    required this.relay,
    required this.features,
    this.store,
    this.renews = false,
    this.expiresAt,
    this.productId,
    this.graceUntil,
    this.stripeCustomer = false,
    this.trialEligible = false,
    this.cloud,
    this.storage,
    this.recordingTier,
  });

  factory Entitlements.fromJson(Map<String, dynamic> j) {
    final plan = Plan.parse(j['plan'] as String?);
    final store = PlanStore.parse(j['store'] as String?);
    return Entitlements(
      plan: plan,
      state: PlanState.parse(j['state'] as String?),
      store: store,
      renews: j['renews'] as bool? ?? false,
      expiresAt: switch (j['expiresAt']) {
        final String s => DateTime.parse(s),
        _ => null,
      },
      productId: j['productId'] as String?,
      graceUntil: switch (j['graceUntil']) {
        final String s => DateTime.parse(s),
        _ => null,
      },
      stripeCustomer: j['stripeCustomer'] as bool? ?? store == PlanStore.stripe,
      trialEligible: j['trialEligible'] as bool? ?? plan == Plan.free,
      relay: RelayEntitlement.fromJson(j['relay'] as Map<String, dynamic>),
      features: PlanFeatures.fromJson(
        j['features'] as Map<String, dynamic>? ?? const {},
      ),
      cloud: CloudPlan.fromJson(j['cloud']),
      storage: switch (j['recording']) {
        {'storage': final Map<dynamic, dynamic> s} => StorageUse.fromJson(
          asJson(s),
        ),
        _ => null,
      },
      recordingTier: switch (j['recording']) {
        {
          'subscription': {
            'product': final String product,
            'state': 'active' || 'trial' || 'grace',
          },
        } =>
          product,
        _ => null,
      },
    );
  }

  /// An account with nothing bought.
  static const free = Entitlements(
    plan: Plan.free,
    state: PlanState.active,
    trialEligible: true,
    relay: RelayEntitlement(monthlyBytes: 1000000000),
    features: PlanFeatures(),
  );

  final Plan plan;
  final PlanState state;
  final PlanStore? store;
  final bool renews;
  final DateTime? expiresAt;

  /// The plan's product (`plus.monthly`, `plus.yearly`, `plus.lifetime`,
  /// `plus.lifetime.founder`); null for free (and from older clouds).
  final String? productId;

  /// While `grace`: when the store stops retrying the payment.
  final DateTime? graceUntil;

  /// The account has a Stripe customer or purchase (Manage opens the portal).
  final bool stripeCustomer;

  /// Plus monthly's free month is still available to this account.
  final bool trialEligible;

  final RelayEntitlement relay;
  final PlanFeatures features;

  /// The cloud bundle (ADR 0118), null without one.
  final CloudPlan? cloud;

  /// The bundle's storage against its cap (`recording.storage`).
  final StorageUse? storage;

  /// The per-camera recording tier paid for now
  /// (`recording.subscription`), apart from [productId].
  final String? recordingTier;

  /// What a hub acts on, as one value: it changes when the plan gives a hub
  /// something else (bought, upgraded, ended, back), not when it renews.
  String get hubTerms => [
    if (isPaid) ...[
      plan.name,
      if (features.hubBackup) 'backup',
      'history${features.alertHistoryDays}',
      if (features.ai) 'ai${features.aiEventsPerDay}',
      if (cloud case final c?)
        '${c.tier.name}/${c.mainRetentionDays}/${c.retentionDays}/${c.capBytes}',
    ],
    'relay${relay.monthlyBytes}+${relay.extraBytes}',
    ?recordingTier,
  ].join(' ');

  /// The bundle while it's paid.
  CloudPlan? get paidCloud => isPaid ? cloud : null;

  /// Whether the account may use [feature] now (ADR 0118): a plan on
  /// hold, expired or refunded allows nothing paid.
  bool allows(PlanFeature feature) =>
      isPaid &&
      switch (feature) {
        PlanFeature.hubBackup => features.hubBackup,
        PlanFeature.settingsSync => features.settingsSync,
        PlanFeature.alertHistory => features.alertHistoryDays > 0,
        PlanFeature.higherAlertLimits => features.higherAlertLimits,
        PlanFeature.ai => features.ai,
      };

  /// The paid features apply now (`hold`, `expired` and `refunded` work
  /// like free).
  bool get isPaid =>
      plan != Plan.free &&
      (state == PlanState.active ||
          state == PlanState.trial ||
          state == PlanState.grace);

  @override
  List<Object?> get props => [
    plan,
    state,
    store,
    renews,
    expiresAt,
    productId,
    graceUntil,
    stripeCustomer,
    trialEligible,
    relay,
    features,
    cloud,
    storage,
    recordingTier,
  ];
}
