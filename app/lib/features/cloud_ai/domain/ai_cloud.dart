import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:equatable/equatable.dart';

/// Cloud AI's error codes (contracts/ai.md).
abstract final class AiErrors {
  /// No account on this phone.
  static const signedOut = 'signed_out';

  /// No key on the cloud, or the Claude API is down (503).
  static const unavailable = 'ai_unavailable';

  /// The owner's plan has no Cloud AI (403).
  static const planRequired = 'plan_required';

  /// The hub isn't linked to this account (403).
  static const notHubOwner = 'not_hub_owner';

  /// Today's questions are used up (429).
  static const rateLimited = 'rate_limited';
}

/// One home's switch (`AiHome`).
class AiHome extends Equatable {
  const AiHome({
    required this.hubId,
    required this.enabled,
    this.utcOffsetMinutes = 0,
  });

  factory AiHome.fromJson(Json j) => AiHome(
    hubId: j['hubId'] as String,
    enabled: j['enabled'] as bool? ?? false,
    utcOffsetMinutes: asInt(j['utcOffsetMinutes']),
  );

  final String hubId;
  final bool enabled;
  final int utcOffsetMinutes;

  @override
  List<Object?> get props => [hubId, enabled, utcOffsetMinutes];
}

/// Today's use against the caps (`AiStatus.usage`).
class AiUsage extends Equatable {
  const AiUsage({
    required this.described,
    required this.describedCap,
    required this.questions,
    required this.questionCap,
    this.resetsAt,
    bool? limitReached,
  }) : limitReached = limitReached ?? described >= describedCap;

  factory AiUsage.fromJson(Json j) => AiUsage(
    described: asInt(j['described']),
    describedCap: asInt(j['describedCap']),
    questions: asInt(j['questions']),
    questionCap: asInt(j['questionCap']),
    resetsAt: parseTimeOrNull(j['resetsAt']),
    limitReached: j['limitReached'] as bool?,
  );

  final int described;
  final int describedCap;
  final int questions;
  final int questionCap;

  /// When the day starts over; null from an older cloud.
  final DateTime? resetsAt;

  /// Nothing more is described today, by count or by spend (so it can be
  /// true under [describedCap]).
  final bool limitReached;

  int get questionsLeft => (questionCap - questions).clamp(0, questionCap);

  @override
  List<Object?> get props => [
    described,
    describedCap,
    questions,
    questionCap,
    resetsAt,
    limitReached,
  ];
}

/// `GET /v1/ai`: whether the plan has Cloud AI, whether the cloud can run
/// it, and each home's switch.
class AiStatus extends Equatable {
  const AiStatus({
    required this.entitled,
    required this.available,
    this.homes = const [],
    this.usage,
  });

  factory AiStatus.fromJson(Json j) => AiStatus(
    entitled: j['entitled'] as bool? ?? false,
    available: j['available'] as bool? ?? false,
    homes: [
      for (final h in asJsonList(j['homes'] ?? const <Object>[]))
        AiHome.fromJson(h),
    ],
    usage: j['usage'] is Map ? AiUsage.fromJson(asJson(j['usage'])) : null,
  );

  final bool entitled;
  final bool available;
  final List<AiHome> homes;
  final AiUsage? usage;

  bool enabledFor(String hubId) =>
      homes.any((h) => h.hubId == hubId && h.enabled);

  @override
  List<Object?> get props => [entitled, available, homes, usage];
}

/// Who wrote a caption: the hub itself (free, local) or Cloud AI.
enum CaptionSource { hub, cloud }

/// An event's one-line description (`{text, source, tags?}`).
class EventCaption extends Equatable {
  const EventCaption({required this.text, required this.source});

  factory EventCaption.fromJson(Json j) => EventCaption(
    text: j['text'] as String,
    source: j['source'] == 'hub' ? CaptionSource.hub : CaptionSource.cloud,
  );

  final String text;
  final CaptionSource source;

  @override
  List<Object?> get props => [text, source];
}

/// The line an event tile shows: Cloud AI's when it has one, else the
/// hub's own (contracts/ai.md "Captions: one line, two sources").
String? pickCaption({EventCaption? cloud, EventCaption? hub}) {
  final text = (cloud ?? hub)?.text.trim();
  return (text == null || text.isEmpty) ? null : text;
}

/// `GET /v1/ai/captions`: event id → its cloud caption.
Map<String, EventCaption> captionsFromJson(Json j) => {
  for (final c in asJsonList(j['captions'] ?? const <Object>[]))
    c['eventId'] as String: EventCaption.fromJson(asJson(c['caption'])),
};

enum SummaryState { ready, pending, none }

/// `GET /v1/ai/summary`: a home's day in a few lines.
class AiSummary extends Equatable {
  const AiSummary({
    required this.day,
    required this.state,
    this.text,
    this.events = 0,
    this.updatedAt,
  });

  factory AiSummary.fromJson(Json j) => AiSummary(
    day: j['day'] as String,
    state: switch (j['state']) {
      'ready' => SummaryState.ready,
      'pending' => SummaryState.pending,
      _ => SummaryState.none,
    },
    text: j['text'] as String?,
    events: asInt(j['events']),
    updatedAt: parseTimeOrNull(j['updatedAt']),
  );

  final String day;
  final SummaryState state;
  final String? text;
  final int events;
  final DateTime? updatedAt;

  @override
  List<Object?> get props => [day, state, text, events, updatedAt];
}

enum ChatRole { user, assistant }

/// One turn of an Ask conversation (the app keeps them; the cloud keeps
/// none).
class ChatTurn extends Equatable {
  const ChatTurn(this.role, this.text);

  final ChatRole role;
  final String text;

  Json toJson() => {'role': role.name, 'text': text};

  @override
  List<Object?> get props => [role, text];
}

/// `POST /v1/ai/chat`'s answer.
class ChatAnswer extends Equatable {
  const ChatAnswer({
    required this.answer,
    this.eventIds = const [],
    this.questionsLeft = 0,
  });

  factory ChatAnswer.fromJson(Json j) => ChatAnswer(
    answer: j['answer'] as String,
    eventIds: asStrings(j['eventIds'] ?? const <Object>[]),
    questionsLeft: asInt(j['questionsLeft']),
  );

  final String answer;
  final List<String> eventIds;
  final int questionsLeft;

  @override
  List<Object?> get props => [answer, eventIds, questionsLeft];
}

/// The longest question and the turns sent back (contracts/ai.md).
const maxQuestionChars = 500;
const maxHistoryTurns = 6;
const maxTurnChars = 2000;

/// Cloud AI as the app sees it (ADR 0116).
abstract interface class AiCloud {
  Future<Result<AiStatus>> status();

  /// The owner's switch for one home; [utcOffsetMinutes] sets which local
  /// day its summary covers.
  Future<Result<AiHome>> setHome(
    String hubId, {
    required bool enabled,
    required int utcOffsetMinutes,
  });

  Future<Result<Map<String, EventCaption>>> captions(
    String hubId, {
    required DateTime since,
  });

  /// [day]: `YYYY-MM-DD` in the home's day; today when null.
  Future<Result<AiSummary>> summary(String hubId, {String? day});

  Future<Result<ChatAnswer>> ask({
    required String question,
    String? hubId,
    List<ChatTurn> history = const [],
  });
}

/// The last [maxHistoryTurns] turns, starting with the user's, each cut to
/// [maxTurnChars] (what the cloud accepts).
List<ChatTurn> historyToSend(List<ChatTurn> turns) {
  var tail = turns.length > maxHistoryTurns
      ? turns.sublist(turns.length - maxHistoryTurns)
      : turns;
  if (tail.isNotEmpty && tail.first.role != ChatRole.user) {
    tail = tail.sublist(1);
  }
  ChatTurn cut(ChatTurn t) => t.text.length > maxTurnChars
      ? ChatTurn(t.role, t.text.substring(0, maxTurnChars))
      : t;
  return [for (final t in tail) cut(t)];
}
