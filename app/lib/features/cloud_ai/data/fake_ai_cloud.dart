import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';

/// Cloud AI in memory: demo mode and tests. Captions and the summary are
/// what [seed] put in; questions get [answers] in turn.
class FakeAiCloud implements AiCloud {
  FakeAiCloud({
    this.entitled = true,
    this.available = true,
    this.answers = const [],
  });

  bool entitled;
  bool available;

  /// Tests: hubs this account doesn't own (`403 not_hub_owner`).
  final Set<String> notOwned = {};
  final List<String> answers;
  final Map<String, bool> homes = {};
  final Map<String, Map<String, EventCaption>> _captions = {};
  final Map<String, AiSummary> _summaries = {};
  int described = 0;

  /// When the day starts over, when known.
  DateTime? resetsAt;
  int questions = 0;
  static const describedCap = 500;
  static const questionCap = 50;

  /// What was asked, oldest first (tests).
  final List<String> asked = [];

  /// The next call fails with this, once.
  AppFailure? failNext;

  void seed(
    String hubId, {
    bool enabled = true,
    Map<String, String> captions = const {},
    AiSummary? summary,
  }) {
    homes[hubId] = enabled;
    _captions[hubId] = {
      for (final e in captions.entries)
        e.key: EventCaption(text: e.value, source: CaptionSource.cloud),
    };
    if (summary != null) _summaries[hubId] = summary;
    described += captions.length;
  }

  Result<T>? _failNext<T>() {
    final f = failNext;
    if (f == null) return null;
    failNext = null;
    return Err(f);
  }

  Result<T>? _fail<T>() {
    final f = failNext;
    if (f != null) {
      failNext = null;
      return Err(f);
    }
    if (!available) {
      return const Err(
        AppFailure(FailureKind.server, code: AiErrors.unavailable, status: 503),
      );
    }
    return null;
  }

  static const _planRequired = AppFailure(
    FailureKind.forbidden,
    code: AiErrors.planRequired,
    status: 403,
  );

  AiUsage get usage => AiUsage(
    described: described,
    describedCap: describedCap,
    questions: questions,
    questionCap: questionCap,
    resetsAt: resetsAt,
  );

  @override
  Future<Result<AiStatus>> status() async =>
      // The cloud answers its status even when it doesn't offer Cloud AI
      // (`available: false`, contracts/ai.md); the other routes are 503.
      _failNext() ??
      Ok(
        AiStatus(
          entitled: entitled,
          available: available,
          homes: [
            for (final e in homes.entries)
              AiHome(hubId: e.key, enabled: e.value),
          ],
          usage: usage,
        ),
      );

  @override
  Future<Result<AiHome>> setHome(
    String hubId, {
    required bool enabled,
    required int utcOffsetMinutes,
  }) async {
    if (_fail<AiHome>() case final f?) return f;
    if (notOwned.contains(hubId)) {
      return const Err(
        AppFailure(
          FailureKind.forbidden,
          code: AiErrors.notHubOwner,
          status: 403,
        ),
      );
    }
    if (enabled && !entitled) return const Err(_planRequired);
    homes[hubId] = enabled;
    return Ok(
      AiHome(
        hubId: hubId,
        enabled: enabled,
        utcOffsetMinutes: utcOffsetMinutes,
      ),
    );
  }

  @override
  Future<Result<Map<String, EventCaption>>> captions(
    String hubId, {
    required DateTime since,
  }) async => _fail() ?? Ok({...?_captions[hubId]});

  @override
  Future<Result<AiSummary>> summary(String hubId, {String? day}) async =>
      _fail() ??
      Ok(
        _summaries[hubId] ??
            AiSummary(day: day ?? '', state: SummaryState.none),
      );

  @override
  Future<Result<ChatAnswer>> ask({
    required String question,
    String? hubId,
    List<ChatTurn> history = const [],
  }) async {
    if (_fail<ChatAnswer>() case final f?) return f;
    if (!entitled) return const Err(_planRequired);
    if (questions >= questionCap) {
      return const Err(
        AppFailure(FailureKind.server, code: AiErrors.rateLimited, status: 429),
      );
    }
    asked.add(question);
    questions++;
    final answer = answers.isEmpty
        ? 'Nothing matched that.'
        : answers[(asked.length - 1) % answers.length];
    return Ok(
      ChatAnswer(answer: answer, questionsLeft: questionCap - questions),
    );
  }
}
