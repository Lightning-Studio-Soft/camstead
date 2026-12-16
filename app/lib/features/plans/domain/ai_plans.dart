import 'package:camstead/features/plans/domain/entitlements.dart';

/// A Cloud AI plan as the app sells it: its name and what a day has.
class AiPlan {
  const AiPlan({
    required this.name,
    required this.descriptionsPerDay,
    required this.questionsPerDay,
  });

  /// The product's name, the same in every language.
  final String name;
  final int descriptionsPerDay;
  final int questionsPerDay;
}

/// The Cloud AI plans (`contracts/plans.md`, `contracts/ai.md` "Today's
/// limits"). This is the one place with Max's name and limits, approved by the
/// owner (ADR 0123 §7). Its price is never here: it's what the store answers,
/// and no store sells it yet, so the app shows nothing of it.
abstract final class AiPlans {
  static const ai = AiPlan(
    name: 'Cloud AI',
    descriptionsPerDay: 500,
    questionsPerDay: 50,
  );
  static const max = AiPlan(
    name: 'Cloud AI Max',
    descriptionsPerDay: 2000,
    questionsPerDay: 200,
  );

  /// [tier]'s, or null for a bundle without Cloud AI.
  static AiPlan? of(CloudTier? tier) => switch (tier) {
    CloudTier.ai => ai,
    CloudTier.aiMax => max,
    _ => null,
  };
}
