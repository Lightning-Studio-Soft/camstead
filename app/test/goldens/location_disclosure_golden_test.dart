import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/settings/presentation/widgets/location_disclosure_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

import '../helpers/themed.dart';

/// Play's prominent disclosure for background location, as the sheet
/// shows it over Home & Away.
void main() {
  screenGolden(
    'location disclosure',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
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
                  child: CsSheet(
                    title: context.l10n.settingsLocationDisclosureTitle,
                    scrollable: true,
                    child: const LocationDisclosureView(),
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
