import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Room names under a new camera's name field (2026-12-04):
/// one tap names it. The field keeps whatever is typed after.
class RoomChips extends StatelessWidget {
  const RoomChips({required this.controller, super.key});
  final TextEditingController controller;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final rooms = [
      ('frontDoor', CsIcons.doorOpen, l.camerasRoomFrontDoor),
      ('backyard', CsIcons.tree, l.camerasRoomBackyard),
      ('living', CsIcons.couch, l.camerasRoomLiving),
      ('garage', CsIcons.garage, l.camerasRoomGarage),
      ('baby', CsIcons.baby, l.camerasRoomBaby),
    ];
    return ValueListenableBuilder(
      valueListenable: controller,
      builder: (context, value, _) => Wrap(
        key: const Key('add.rooms'),
        spacing: CsSpace.s8,
        runSpacing: CsSpace.s8,
        children: [
          for (final (id, icon, name) in rooms)
            CsChip(
              key: Key('add.room.$id'),
              label: name,
              icon: icon,
              selected: value.text.trim() == name,
              onTap: () => controller.value = TextEditingValue(
                text: name,
                selection: TextSelection.collapsed(offset: name.length),
              ),
            ),
        ],
      ),
    );
  }
}
