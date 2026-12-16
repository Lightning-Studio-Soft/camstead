import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/pairing/data/move_to_hub.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// In a hub's settings: cameras still on this phone's own hub ("Phone
/// only") move to this hub any time, not only right after pairing (ADR
/// 0018; owner, 2026-12-09). Nothing shows when there are none to move.
class MoveCamerasRow extends StatefulWidget {
  const MoveCamerasRow({super.key});

  @override
  State<MoveCamerasRow> createState() => _MoveCamerasRowState();
}

class _MoveCamerasRowState extends State<MoveCamerasRow> {
  int _count = 0;

  @override
  void initState() {
    super.initState();
    unawaited(_recount());
  }

  Future<void> _recount() async {
    if (GetIt.I<PhoneHub>().hubId == null) {
      if (_count != 0) setState(() => _count = 0);
      return;
    }
    final n = await MoveToHub(
      phoneHub: GetIt.I<PhoneHub>(),
      sessions: GetIt.I<HubSessions>(),
    ).camerasToMove();
    if (mounted) setState(() => _count = n);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    if (_count == 0) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s16),
      child: CsGroup(
        children: [
          CsRow(
            key: const Key('hub.moveCameras'),
            icon: CsIconsFill.videoCamera,
            title: l.settingsMoveCameras,
            subtitle: PlatformCaps.current.desktop
                ? l.desktopMoveCamerasLeft(_count)
                : l.settingsMoveCamerasLeft(_count),
            onTap: () async {
              await context.push(SettingsPaths.moveCameras);
              await _recount();
            },
          ),
        ],
      ),
    );
  }
}
