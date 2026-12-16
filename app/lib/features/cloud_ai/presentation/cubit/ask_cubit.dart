import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class AskState extends Equatable {
  const AskState({
    this.turns = const [],
    this.sending = false,
    this.questionsLeft,
    this.failure,
  });

  /// The conversation, oldest first: kept on this phone only.
  final List<ChatTurn> turns;
  final bool sending;
  final int? questionsLeft;

  /// Why the last question got no answer.
  final AppFailure? failure;

  bool get limitReached =>
      questionsLeft == 0 || failure?.code == AiErrors.rateLimited;

  @override
  List<Object?> get props => [turns, sending, questionsLeft, failure];
}

/// "Ask about your cameras" (ADR 0116): questions about the account's
/// described events. The cloud keeps no conversation; this cubit does.
class AskCubit extends Cubit<AskState> {
  AskCubit({required AiCloud cloud, this.hubId, int? questionsLeft})
    : _cloud = cloud,
      super(AskState(questionsLeft: questionsLeft));

  final AiCloud _cloud;
  final String? hubId;

  /// Sends [question]; empty, too long or while one is out: nothing.
  Future<void> ask(String question) async {
    final q = question.trim();
    if (q.isEmpty || q.length > maxQuestionChars || state.sending) return;
    final before = state.turns;
    emit(
      AskState(
        turns: [...before, ChatTurn(ChatRole.user, q)],
        sending: true,
        questionsLeft: state.questionsLeft,
      ),
    );
    final r = await _cloud.ask(question: q, hubId: hubId, history: before);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          AskState(
            turns: [...state.turns, ChatTurn(ChatRole.assistant, value.answer)],
            questionsLeft: value.questionsLeft,
          ),
        );
      case Err(:final failure):
        // The unanswered question goes, so the next one starts clean.
        emit(
          AskState(
            turns: before,
            questionsLeft: failure.code == AiErrors.rateLimited
                ? 0
                : state.questionsLeft,
            failure: failure,
          ),
        );
    }
  }
}
