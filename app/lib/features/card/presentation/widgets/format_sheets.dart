import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Formatting erases every recording on the card, so it's asked twice:
/// first a confirm that says so, then a hold that says so again. Resolves
/// true only when both went through.
Future<bool> confirmFormat(BuildContext context) async {
  final l = context.l10n;
  final first = await showCsConfirm(
    context,
    title: l.cardFormatConfirm1,
    helper: l.cardFormatConfirm1Helper,
    confirmLabel: l.cardContinue,
    cancelLabel: l.commonCancel,
    confirmKey: const Key('card.format.continue'),
  );
  if (!first || !context.mounted) return false;
  final second = await showCsSheet<bool>(
    context,
    title: l.cardFormatConfirm2,
    builder: (_) => const FormatHoldBody(),
  );
  return second ?? false;
}

/// The second step: the recordings go, and a hold to format.
class FormatHoldBody extends StatelessWidget {
  const FormatHoldBody({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          l.cardFormatConfirm2Helper,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s20),
        CsHoldButton(
          key: const Key('card.format.hold'),
          label: l.cardFormatHold,
          hint: l.cardFormatHoldHint,
          icon: CsIcons.trash,
          onConfirmed: () => Navigator.of(context).pop(true),
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.ghost(
          key: const Key('card.format.cancel'),
          label: l.commonCancel,
          expand: true,
          size: CsButtonSize.large,
          onPressed: () => Navigator.of(context).pop(false),
        ),
      ],
    );
  }
}
