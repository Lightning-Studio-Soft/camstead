import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// The terms line, directly above the button it names (clickwrap,
/// contracts/accounts.md "Accepting the terms"): "By tapping [button], you
/// agree to the Terms of Service." and "How we use your data: Privacy
/// Policy.", in body colour, never greyed. Two lines: the legal lines'
/// exception to the one-line helper rule (ADR 0124).
class TermsLine extends StatelessWidget {
  const TermsLine({required this.button, super.key});

  /// The label of the button under it ("Continue", "Agree").
  final String button;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      key: const Key('terms.line'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _LinkedText(
          sentence: (link) => l.termsLine(button, link),
          link: l.termsLinkTerms,
          linkKey: const Key('terms.terms'),
          onTap: () => unawaited(Links.open(SiteLinks.terms)),
        ),
        const SizedBox(height: CsSpace.s4),
        _LinkedText(
          sentence: l.termsPrivacyLine,
          link: l.termsLinkPrivacy,
          linkKey: const Key('terms.privacy'),
          onTap: () => unawaited(Links.open(SiteLinks.privacy)),
        ),
      ],
    );
  }
}

/// A sentence with one link in it, wherever the language puts it.
/// A sentence with one link in it, wherever the language puts it. The link
/// is a span of the sentence, so it wraps with it (find it in tests with
/// `find.textRange.ofSubstring`).
class _LinkedText extends StatefulWidget {
  const _LinkedText({
    required this.sentence,
    required this.link,
    required this.linkKey,
    required this.onTap,
  });

  final String Function(String link) sentence;
  final String link;
  final Key linkKey;
  final VoidCallback onTap;

  @override
  State<_LinkedText> createState() => _LinkedTextState();
}

class _LinkedTextState extends State<_LinkedText> {
  static const _mark = '\u0000';
  late final _tap = TapGestureRecognizer()..onTap = () => widget.onTap();

  @override
  void dispose() {
    _tap.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final style = t.text.caption.copyWith(color: t.colors.ink);
    final linkStyle = style.copyWith(
      color: t.colors.primary,
      fontWeight: FontWeight.w600,
      decoration: TextDecoration.underline,
      decorationColor: t.colors.primary,
    );
    final parts = widget.sentence(_mark).split(_mark);
    return Text.rich(
      key: widget.linkKey,
      TextSpan(
        style: style,
        children: [
          TextSpan(text: parts.first),
          TextSpan(
            text: widget.link,
            style: linkStyle,
            recognizer: _tap,
            mouseCursor: SystemMouseCursors.click,
          ),
          if (parts.length > 1) TextSpan(text: parts.skip(1).join()),
        ],
      ),
      textAlign: TextAlign.center,
    );
  }
}

/// The agreement in a sheet: the line, both links and Agree, with Not now
/// to leave it (account actions then ask again). The sheet's title says
/// "Before you start" or "We've updated our terms".
class TermsSheetBody extends StatelessWidget {
  const TermsSheetBody({required this.onAnswer, super.key});

  final ValueChanged<bool> onAnswer;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      key: const Key('terms.sheet'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Icon(CsIconsFill.scroll, size: 44, color: t.colors.primary),
        const SizedBox(height: CsSpace.s16),
        TermsLine(button: l.termsAgree),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('terms.agree'),
          label: l.termsAgree,
          onPressed: () => onAnswer(true),
        ),
        const SizedBox(height: CsSpace.s4),
        CsButton.ghost(
          key: const Key('terms.later'),
          label: l.termsNotNow,
          onPressed: () => onAnswer(false),
        ),
      ],
    );
  }
}

/// Shows the agreement; true once the person agreed (recorded by
/// [TermsCubit.agree]).
Future<bool> showTermsSheet(
  BuildContext context,
  TermsCubit terms,
  TermsAsk ask,
) async {
  final l = context.l10n;
  final yes = await showCsSheet<bool>(
    context,
    title: ask == TermsAsk.firstRun ? l.termsFirstTitle : l.termsUpdatedTitle,
    scrollable: true,
    builder: (ctx) => TermsSheetBody(onAnswer: (v) => Navigator.of(ctx).pop(v)),
  );
  if (yes != true) return false;
  return await terms.agree();
}

/// The app's way to ask: the sheet over whatever the root navigator shows.
Future<bool> presentTermsOverRoot(TermsAsk ask) async {
  final g = GetIt.I;
  if (!g.isRegistered<GoRouter>() || !g.isRegistered<TermsCubit>()) {
    return true;
  }
  final ctx = g<GoRouter>().routerDelegate.navigatorKey.currentContext;
  // No screen to ask on: never a block.
  if (ctx == null || !ctx.mounted) return true;
  return await showTermsSheet(ctx, g<TermsCubit>(), ask);
}

/// At a calm moment (the home screen in front, never over live view, a
/// doorbell, talk or an alert just opened: the caller checks it's in
/// front, [inFront] again once the account was read): "We've updated our
/// terms", once a run, when it's due.
Future<void> askTermsIfDue(
  BuildContext context, {
  required bool Function() inFront,
}) async {
  final g = GetIt.I;
  if (!g.isRegistered<TermsCubit>()) return;
  final terms = g<TermsCubit>();
  if (terms.state.asked) return;
  await terms.check();
  if (!context.mounted || !terms.state.due || terms.state.asked) return;
  if (!inFront()) return;
  terms.asked();
  await showTermsSheet(context, terms, TermsAsk.updated);
}
