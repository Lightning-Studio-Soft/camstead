import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/ask_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class AskScreen extends StatelessWidget {
  const AskScreen({this.questionsLeft, super.key});

  final int? questionsLeft;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider<AskCubit>(
      create: (_) => GetIt.I<AskCubit>(param1: hub, param2: questionsLeft),
      child: const AskView(),
    ),
  );
}

/// "Ask your cameras" (ADR 0116): a conversation about the account's
/// described events, kept on this phone.
class AskView extends StatefulWidget {
  const AskView({super.key});

  @override
  State<AskView> createState() => _AskViewState();
}

class _AskViewState extends State<AskView> {
  final _text = TextEditingController();

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _send() {
    final q = _text.text;
    if (q.trim().isEmpty) return;
    _text.clear();
    unawaited(context.read<AskCubit>().ask(q));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocConsumer<AskCubit, AskState>(
      listenWhen: (a, b) => b.failure != null && a.failure != b.failure,
      listener: (context, s) => s.limitReached
          ? CsToast.show(context, l.cloudAiAskLimit, kind: CsToastKind.warning)
          : showFailure(context, s.failure),
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.cloudAiAskTitle)),
        body: SafeArea(
          left: false,
          right: false,
          top: false,
          child: Column(
            children: [
              Expanded(
                child: s.turns.isEmpty
                    ? CsEmptyState(
                        key: const Key('cloudAi.ask.empty'),
                        icon: CsIconsFill.chatCircleText,
                        title: l.cloudAiAskEmptyTitle,
                        helper: l.cloudAiAskEmptyHelper,
                      )
                    : ListView(
                        key: const Key('cloudAi.ask.list'),
                        reverse: true,
                        padding: CsLayout.inset(
                          context,
                          const EdgeInsets.all(CsSpace.screen),
                        ),
                        children: [
                          if (s.sending)
                            const Align(
                              alignment: AlignmentDirectional.centerStart,
                              child: SizedBox(
                                width: 120,
                                child: CsSkeleton(height: 40),
                              ),
                            ),
                          for (final (i, turn) in s.turns.reversed.indexed)
                            CsEntrance(
                              key: ValueKey('turn.${s.turns.length - i}'),
                              child: _Bubble(turn: turn),
                            ),
                        ],
                      ),
              ),
              if (s.questionsLeft case final left?)
                Padding(
                  padding: CsLayout.inset(
                    context,
                    const EdgeInsets.symmetric(horizontal: CsSpace.screen),
                  ),
                  child: CsFootnote(l.cloudAiQuestionsLeft(left)),
                ),
              Padding(
                padding: CsLayout.inset(
                  context,
                  const EdgeInsets.fromLTRB(
                    CsSpace.screen,
                    CsSpace.s8,
                    CsSpace.screen,
                    CsSpace.s12,
                  ),
                ),
                child: Row(
                  children: [
                    Expanded(
                      child: TextField(
                        key: const Key('cloudAi.ask.field'),
                        controller: _text,
                        enabled: !s.limitReached,
                        maxLength: maxQuestionChars,
                        minLines: 1,
                        maxLines: 4,
                        textInputAction: TextInputAction.send,
                        onSubmitted: (_) => _send(),
                        decoration: InputDecoration(
                          hintText: l.cloudAiAskHint,
                          counterText: '',
                        ),
                      ),
                    ),
                    const SizedBox(width: CsSpace.s8),
                    CsCircleButton(
                      key: const Key('cloudAi.ask.send'),
                      icon: CsIconsFill.paperPlaneRight,
                      semanticsLabel: l.cloudAiAskSend,
                      variant: CsCircleVariant.primary,
                      onPressed: s.sending || s.limitReached ? null : _send,
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _Bubble extends StatelessWidget {
  const _Bubble({required this.turn});

  final ChatTurn turn;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final mine = turn.role == ChatRole.user;
    return Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s8),
      child: Align(
        alignment: mine
            ? AlignmentDirectional.centerEnd
            : AlignmentDirectional.centerStart,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 320),
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: mine ? t.colors.primary : t.colors.surfaceRaised,
              borderRadius: t.radii.cardBr,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: CsSpace.s12,
                vertical: CsSpace.s8,
              ),
              child: Text(
                turn.text,
                style: t.text.body.copyWith(
                  color: mine ? t.colors.onPrimary : t.colors.ink,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
