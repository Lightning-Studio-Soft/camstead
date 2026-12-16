import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// The zone's brush (Draw or Erase) and All and Clear: the zone editor and
/// "Tune this camera".
class ZoneTools extends StatelessWidget {
  const ZoneTools({
    required this.erase,
    required this.onErase,
    required this.onAll,
    required this.onClear,
    super.key,
  });

  /// The finger clears cells instead of adding them.
  final bool erase;
  final ValueChanged<bool> onErase;

  /// Null when there's nothing left to add, or to clear.
  final VoidCallback? onAll;
  final VoidCallback? onClear;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSegmented<bool>(
          key: const Key('zone.brush'),
          segments: [
            CsSegment(
              key: const Key('zone.draw'),
              value: false,
              label: l.detectionZoneDraw,
              icon: CsIcons.paintBrush,
            ),
            CsSegment(
              key: const Key('zone.erase'),
              value: true,
              label: l.detectionZoneErase,
              icon: CsIcons.eraser,
            ),
          ],
          selected: erase,
          onChanged: onErase,
        ),
        const SizedBox(height: CsSpace.s12),
        LayoutBuilder(
          builder: (context, box) {
            final all = CsButton.secondary(
              key: const Key('zone.all'),
              icon: CsIcons.selectionAll,
              label: l.detectionZoneAll,
              onPressed: onAll,
            );
            final clear = CsButton.secondary(
              key: const Key('zone.clear'),
              icon: CsIcons.selectionSlash,
              label: l.detectionZoneClear,
              onPressed: onClear,
            );
            // Large text in a narrow column: one above the other.
            if (box.maxWidth < MediaQuery.textScalerOf(context).scale(170)) {
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  all,
                  const SizedBox(height: CsSpace.s8),
                  clear,
                ],
              );
            }
            return Row(
              children: [
                Expanded(child: all),
                const SizedBox(width: CsSpace.s12),
                Expanded(child: clear),
              ],
            );
          },
        ),
      ],
    );
  }
}
