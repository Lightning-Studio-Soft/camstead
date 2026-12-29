import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/pairing/presentation/widgets/add_home.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// "Switch home", from the home's name on Cameras: this phone's homes, and
/// Add another home.
Future<void> showSwitchHome(BuildContext context) => showCsSheet<void>(
  context,
  title: context.l10n.camerasSwitchHub,
  scrollable: true,
  builder: (ctx) => SwitchHomeBody(
    onAdd: () {
      Navigator.of(ctx).pop();
      unawaited(addHome(context));
    },
  ),
);

/// The list of [showSwitchHome]; a tap on a home closes the sheet and opens
/// it.
class SwitchHomeBody extends StatelessWidget {
  const SwitchHomeBody({required this.onAdd, super.key});

  final VoidCallback onAdd;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final sessions = GetIt.I<HubSessions>();
    final phone = GetIt.I<PhoneHub>();
    final here = Icon(
      CsIconsFill.checkCircle,
      color: context.cs.colors.primary,
    );
    return CsGroup(
      children: [
        for (final h in sessions.hubs)
          CsRow(
            key: Key('hub.${h.id}'),
            icon: CsIconsFill.houseLine,
            title: h.name,
            // The one this phone runs itself: its cameras are only on their
            // own Wi-Fi.
            subtitle: !isPhoneHub(phone, h.id) || phone.home
                ? null
                : PlatformCaps.current.desktop
                ? l.desktopHubThisComputer
                : l.pairingPhoneOnly,
            trailing: h.id == sessions.activeHub?.id && !sessions.isDemo
                ? here
                : null,
            onTap: () {
              Navigator.of(context).pop();
              unawaited(sessions.switchTo(h.id));
            },
          ),
        if (sessions.isDemo)
          CsRow(icon: CsIconsFill.sparkle, title: l.commonDemo, trailing: here),
        CsRow(
          key: const Key('hub.addHome'),
          icon: CsIconsBold.plus,
          title: l.pairingAddHome,
          onTap: onAdd,
        ),
      ],
    );
  }
}
