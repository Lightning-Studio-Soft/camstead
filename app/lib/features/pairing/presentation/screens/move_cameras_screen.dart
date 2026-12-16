import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/features/pairing/presentation/widgets/move_cameras_card.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Move cameras, from the hub's settings (ADR 0018): the same card as
/// right after pairing. Back to the settings once every camera moved or
/// on Not now; the cameras that stayed show here.
class MoveCamerasScreen extends StatelessWidget {
  const MoveCamerasScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Scaffold(
      appBar: CsAppBar(title: Text(l.settingsMoveCameras)),
      body: ListView(
        padding: CsLayout.inset(
          context,
          const EdgeInsets.fromLTRB(
            CsSpace.screen,
            CsSpace.s8,
            CsSpace.screen,
            CsSpace.s40,
          ),
        ),
        children: [
          MoveCamerasCard(
            hubName: GetIt.I<HubSessions>().activeHub?.name ?? '',
            onDone: () {
              if (context.mounted && context.canPop()) context.pop();
            },
          ),
        ],
      ),
    );
  }
}
