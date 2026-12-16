import 'dart:async';

import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Add camera → a brand → "Get it ready": the lines of what to switch on in
/// the camera's own app or page first, the maker's page for them, and "It's
/// ready" to go on to the brand's form. The lines are the catalog's
/// (`ready`, `hub/crates/camstead-presets/catalog.json`), so a hub and the
/// app say the same thing.

/// Asks the owner to get the camera ready: true to go on to the form. A hub
/// that sends no lines for the brand (an older one) goes straight on.
Future<bool> askReady(BuildContext context, BrandName name) async {
  final ready = name.brand.ready;
  if (ready == null || ready.steps.isEmpty) return true;
  final ok = await showCsSheet<bool>(
    context,
    title: context.l10n.brandPresetsReadyTitle,
    scrollable: true,
    builder: (_) => BrandReadySheet(
      brand: name.name,
      ready: ready,
      // Reolink: Camstead does the setup, so there is nothing to do first.
      camsteadSetsUp: name.brand.presets.any((p) => p.driver == 'reolink'),
    ),
  );
  return ok ?? false;
}

/// What the sheet shows under its title.
class BrandReadySheet extends StatelessWidget {
  const BrandReadySheet({
    required this.brand,
    required this.ready,
    this.camsteadSetsUp = false,
    super.key,
  });

  final String brand;
  final CatalogReady ready;

  /// Camstead does the setup (Reolink): no page to open, "Continue".
  final bool camsteadSetsUp;

  Future<void> _open(BuildContext context, Uri page) async {
    final failed = context.l10n.brandPresetsGuideFailed;
    final opened = await Links.open(page);
    if (!opened && context.mounted) {
      CsToast.show(context, failed, kind: CsToastKind.warning);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    // Only a page that matches the steps (high or medium), never a general one.
    final page = camsteadSetsUp ? null : ready.guide;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          brand,
          key: const Key('add.ready.brand'),
          style: t.text.caption.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        for (var i = 0; i < ready.steps.length; i++) ...[
          if (i > 0) const SizedBox(height: CsSpace.s12),
          _Step(
            key: Key('add.ready.step.${i + 1}'),
            number: i + 1,
            text: ready.steps[i],
          ),
        ],
        const SizedBox(height: CsSpace.s24),
        if (page != null) ...[
          CsButton.secondary(
            key: const Key('add.ready.guide'),
            label: l.brandPresetsReadyGuide,
            icon: CsIcons.arrowSquareOut,
            onPressed: () => unawaited(_open(context, page)),
          ),
          const SizedBox(height: CsSpace.s8),
        ],
        CsButton(
          key: const Key('add.ready.done'),
          label: camsteadSetsUp
              ? l.brandPresetsReadyContinue
              : l.brandPresetsReadyDone,
          onPressed: () => Navigator.of(context).pop(true),
        ),
      ],
    );
  }
}

/// One numbered line: the digit in a soft round, the words beside it.
class _Step extends StatelessWidget {
  const _Step({required this.number, required this.text, super.key});

  final int number;
  final String text;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    // The round grows with the text, so a big digit stays inside it.
    final round = MediaQuery.textScalerOf(context).scale(CsSpace.s24);
    return Semantics(
      label: '${l.brandPresetsReadyStep(number)}: $text',
      excludeSemantics: true,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: round,
            height: round,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: t.colors.primaryContainer,
              shape: BoxShape.circle,
            ),
            child: Text(
              '$number',
              style: t.text.badge.copyWith(color: t.colors.onPrimaryContainer),
            ),
          ),
          const SizedBox(width: CsSpace.s12),
          Expanded(child: Text(text, style: t.text.body)),
        ],
      ),
    );
  }
}
