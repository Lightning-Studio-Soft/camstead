import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/account/presentation/widgets/terms_line.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

import '../helpers/themed.dart';

/// The terms (contracts/accounts.md "Accepting the terms"): the line over
/// its button, and the sheet that asks before setting up and after the
/// terms change. In Lagoon, Lagoon Night and Sunrise, at 1x and 2x text.
void main() {
  screenGolden(
    'terms line',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => Scaffold(
          body: Padding(
            padding: const EdgeInsets.all(CsSpace.screen),
            child: Column(
              mainAxisAlignment: MainAxisAlignment.end,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                TermsLine(button: context.l10n.commonContinue),
                const SizedBox(height: CsSpace.s16),
                CsButton.secondary(
                  label: context.l10n.accountContinueEmail,
                  icon: CsIconsFill.envelopeSimple,
                  onPressed: () {},
                ),
              ],
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'terms sheet updated',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.termsUpdatedTitle,
          TermsSheetBody(onAnswer: (_) {}),
        ),
      ),
    ),
  );

  screenGolden(
    'terms sheet first run',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.termsFirstTitle,
          TermsSheetBody(onAnswer: (_) {}),
        ),
      ),
    ),
  );
}

/// A sheet as it sits over a screen.
Widget _sheet(String title, Widget child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, scrollable: true, child: child),
          ),
        ),
      ),
    );
  },
);
