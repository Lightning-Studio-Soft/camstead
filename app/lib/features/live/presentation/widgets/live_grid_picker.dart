import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Which cameras are in the live grid, and their order (ADR 0047): the
/// picked ones first, held and dragged to move; a tap takes one out or
/// puts one in, up to [max]. Resolves to the new order, or null.
Future<List<String>?> showLiveGridPicker(
  BuildContext context, {
  required List<Camera> cameras,
  required List<String> selection,
  required int max,
}) => showCsSheet<List<String>>(
  context,
  title: context.l10n.liveGridPickTitle,
  scrollable: true,
  builder: (_) =>
      LiveGridPicker(cameras: cameras, selection: selection, max: max),
);

class LiveGridPicker extends StatefulWidget {
  const LiveGridPicker({
    required this.cameras,
    required this.selection,
    required this.max,
    super.key,
  });

  final List<Camera> cameras;
  final List<String> selection;
  final int max;

  @override
  State<LiveGridPicker> createState() => _LiveGridPickerState();
}

class _LiveGridPickerState extends State<LiveGridPicker> {
  late final Map<String, Camera> _byId = {
    for (final c in widget.cameras) c.id: c,
  };
  late final List<String> _picked = [
    for (final id in widget.selection)
      if (_byId.containsKey(id)) id,
  ];

  bool get _full => _picked.length >= widget.max;

  void _toggle(String id) => setState(() {
    if (!_picked.remove(id) && !_full) _picked.add(id);
  });

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final others = [
      for (final c in widget.cameras)
        if (!_picked.contains(c.id)) c,
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          l.liveGridPickHelper(widget.max),
          key: const Key('grid.pickHelper'),
          style: t.text.caption,
        ),
        if (_picked.isNotEmpty) ...[
          CsSectionHeader(title: l.liveGridInGrid),
          _Card(
            child: ReorderableListView(
              key: const Key('grid.picked'),
              shrinkWrap: true,
              physics: const NeverScrollableScrollPhysics(),
              buildDefaultDragHandles: false,
              proxyDecorator: (child, _, _) => Material(
                type: MaterialType.transparency,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: t.colors.surfaceRaised,
                    borderRadius: t.radii.cardBr,
                    boxShadow: t.shadowSoft,
                  ),
                  child: child,
                ),
              ),
              onReorderItem: (from, to) =>
                  setState(() => _picked.insert(to, _picked.removeAt(from))),
              children: [
                for (final (i, id) in _picked.indexed)
                  CsRow(
                    key: ValueKey('grid.picked.$id'),
                    icon: CsIconsFill.checkSquare,
                    title: _byId[id]!.name,
                    onTap: () => _toggle(id),
                    trailing: ReorderableDragStartListener(
                      index: i,
                      child: Semantics(
                        label: l.liveGridMove,
                        child: Padding(
                          padding: const EdgeInsets.all(CsSpace.s4),
                          child: Icon(
                            CsIconsBold.dotsSixVertical,
                            key: Key('grid.handle.$id'),
                            color: t.colors.inkMuted,
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ],
        if (others.isNotEmpty) ...[
          CsSectionHeader(title: l.liveGridOthers),
          CsGroup(
            children: [
              for (final c in others)
                CsRow(
                  key: ValueKey('grid.other.${c.id}'),
                  icon: CsIcons.square,
                  title: c.name,
                  showChevron: false,
                  onTap: _full ? null : () => _toggle(c.id),
                ),
            ],
          ),
        ],
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('grid.pickDone'),
          label: l.commonDone,
          onPressed: _picked.isEmpty
              ? null
              : () => Navigator.of(context).pop([..._picked]),
        ),
      ],
    );
  }
}

/// The picked rows' card, as a [CsGroup] draws it.
class _Card extends StatelessWidget {
  const _Card({required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Container(
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        color: t.colors.surfaceRaised,
        borderRadius: t.radii.cardBr,
        boxShadow: t.shadowSoft,
        border: t.isDark
            ? Border.all(color: t.colors.line.withValues(alpha: 0.7))
            : null,
      ),
      child: child,
    );
  }
}
