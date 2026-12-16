import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Shows the account's recovery code (ADR 0028). With [isNew], it was just
/// made: "Saved it" resolves true, and only then is it kept and used.
/// [helper] says what it opens (backups by default).
Future<bool> showRecoveryCode(
  BuildContext context,
  RecoveryCode code, {
  required bool isNew,
  String? helper,
}) async =>
    await showCsSheet<bool>(
      context,
      title: context.l10n.homesCodeTitle,
      scrollable: true,
      builder: (_) =>
          RecoveryCodeView(code: code, isNew: isNew, helper: helper),
    ) ??
    false;

/// The code in groups of four, Copy, and "Saved it" (or Done).
class RecoveryCodeView extends StatelessWidget {
  const RecoveryCodeView({
    required this.code,
    required this.isNew,
    this.helper,
    super.key,
  });

  final RecoveryCode code;
  final bool isNew;

  /// What the code opens; the backups' line when null.
  final String? helper;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final groups = code.grouped.split('-');
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          helper ?? l.homesCodeHelper,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        Container(
          key: const Key('code.value'),
          padding: const EdgeInsets.all(CsSpace.s16),
          decoration: BoxDecoration(
            color: t.colors.surface,
            borderRadius: t.radii.cardBr,
            border: Border.all(color: t.colors.line),
          ),
          child: Wrap(
            alignment: WrapAlignment.center,
            spacing: CsSpace.s12,
            runSpacing: CsSpace.s8,
            children: [
              for (final g in groups)
                Text(
                  g,
                  style: t.text.headline.copyWith(
                    letterSpacing: 2,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
            ],
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton.secondary(
          key: const Key('code.copy'),
          label: l.homesCodeCopy,
          icon: CsIconsFill.copy,
          onPressed: () async {
            await Clipboard.setData(ClipboardData(text: code.grouped));
            if (context.mounted) CsToast.show(context, l.homesCodeCopied);
          },
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton(
          key: const Key('code.saved'),
          label: isNew ? l.homesCodeSaved : l.commonDone,
          onPressed: () => Navigator.of(context).pop(true),
        ),
      ],
    );
  }
}
