import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

import '../helpers/themed.dart';

/// Away from home: choosing Home only on a hub that reaches outside asks
/// first (the confirm sheet, as `showCsConfirm` draws it).
void main() {
  screenGolden(
    'away off confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) {
          final t = context.cs;
          final l = context.l10n;
          return Scaffold(
            body: Container(
              color: t.colors.scrim.withValues(alpha: 0.45),
              alignment: Alignment.bottomCenter,
              child: Material(
                color: t.colors.surfaceRaised,
                shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
                child: Padding(
                  padding: const EdgeInsets.only(top: CsSpace.s24),
                  child: CsSheet(
                    title: l.settingsAwayOffConfirm,
                    child: CsConfirmBody(
                      helper: l.settingsAwayOffConfirmHelper,
                      confirmLabel: l.settingsAwayOff,
                      cancelLabel: l.commonCancel,
                      destructive: true,
                    ),
                  ),
                ),
              ),
            ),
          );
        },
      ),
    ),
  );
}
