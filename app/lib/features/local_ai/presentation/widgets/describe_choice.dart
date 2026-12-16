import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// What Cloud AI describes on a camera (ADR 0123 §2): everything, people,
/// pets and vehicles, or people and pets. Rings, packages and crying count
/// in each.
class DescribeChoice extends StatelessWidget {
  const DescribeChoice({
    required this.selected,
    required this.onChanged,
    super.key,
  });

  final AiDescribe selected;

  /// Null: shown, not changeable.
  final ValueChanged<AiDescribe>? onChanged;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final c = context.cs.colors;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsSectionHeader(title: l.localAiDescribeTitle),
        CsGroup(
          children: [
            for (final d in AiDescribe.values)
              Semantics(
                inMutuallyExclusiveGroup: true,
                checked: d == selected,
                child: CsRow(
                  key: Key('describe.${d.name}'),
                  icon: switch (d) {
                    AiDescribe.everything => CsIconsFill.sparkle,
                    AiDescribe.vehicles => CsIconsFill.car,
                    AiDescribe.people => CsIconsFill.person,
                  },
                  title: switch (d) {
                    AiDescribe.everything => l.localAiDescribeEverything,
                    AiDescribe.vehicles => l.localAiDescribeVehicles,
                    AiDescribe.people => l.localAiDescribePeople,
                  },
                  showChevron: false,
                  trailing: Icon(
                    d == selected ? CsIconsFill.checkCircle : CsIcons.circle,
                    color: d == selected ? c.primary : c.inkMuted,
                  ),
                  onTap: onChanged == null || d == selected
                      ? null
                      : () => onChanged!(d),
                ),
              ),
          ],
        ),
        const SizedBox(height: CsSpace.s8),
        CsFootnote(l.localAiDescribeNote),
      ],
    );
  }
}
