import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/card/card_routes.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// What only a hub that stays on at home can do. In "Phone only" (the hub
/// runs inside the app, only while it's open) these show, marked, with a
/// sheet that says why and how to get one, instead of hiding.
enum HubOnly {
  cloudRecording,
  homeAway,
  clipStorage,
  email,

  /// Phone only runs these only while the app is open; a hub, always.
  automations,
  recordToPhone,
  timelapse,

  /// Phone only reaches cameras on the home Wi-Fi; a hub at home, from
  /// anywhere (ADR 0048).
  awayViewing,
}

/// The hub is this app's own, and it isn't the home's always-on hub (Use as
/// hub): the [HubOnly] features need a real one.
bool phoneOnly() => phoneOnlyActive();

/// Why [feature] needs a hub, and the ways to get one: pair a hub, or (on
/// Android) make this phone the hub. For recording, first what needs no
/// hub: the camera's own card ([cameraId]'s SD card page, or the cameras
/// to pick one).
Future<void> showNeedsHub(
  BuildContext context,
  HubOnly feature, {
  String? cameraId,
}) => showCsSheet<void>(
  context,
  title: context.l10n.settingsHubOnlyTitle,
  scrollable: true,
  builder: (ctx) => NeedsHubBody(
    feature: feature,
    canBeHome: GetIt.I<PhoneHub>().canBeHome,
    cardPath: cameraId == null
        ? SettingsPaths.cameras
        : CardPaths.card(cameraId),
    onGo: (path) {
      Navigator.of(ctx).pop();
      unawaited(context.push(path));
    },
  ),
);

/// The sheet's content: why, the camera's card for recording, the two
/// kinds of hub, Pair hub.
class NeedsHubBody extends StatelessWidget {
  const NeedsHubBody({
    required this.feature,
    required this.canBeHome,
    required this.onGo,
    this.cardPath,
    super.key,
  });
  final HubOnly feature;

  /// Recording without a hub: where the camera's card is set up.
  final String? cardPath;

  /// Android: this phone can be the hub ("Use as hub").
  final bool canBeHome;
  final ValueChanged<String> onGo;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    // The camera records to its own card with no hub (ADR 0033).
    final card = switch (feature) {
      HubOnly.cloudRecording ||
      HubOnly.clipStorage ||
      HubOnly.recordToPhone => cardPath,
      _ => null,
    };
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          switch (feature) {
            HubOnly.cloudRecording => l.settingsHubOnlyCloudRecording,
            HubOnly.homeAway => l.settingsHubOnlyHomeAway,
            HubOnly.clipStorage => l.settingsHubOnlyClipStorage,
            // The hub's own email (features/email).
            HubOnly.email => l.emailHubOnly,
            HubOnly.automations => l.settingsHubOnlyAutomations,
            HubOnly.recordToPhone => l.settingsHubOnlyRecordToPhone,
            HubOnly.timelapse => l.settingsHubOnlyTimelapse,
            HubOnly.awayViewing => l.networkHubOnlyAway,
          },
          key: const Key('needsHub.why'),
          style: t.text.body,
        ),
        if (card != null) ...[
          const SizedBox(height: CsSpace.s16),
          CsGroup(
            children: [
              CsRow(
                key: const Key('needsHub.card'),
                icon: CsIconsFill.filmStrip,
                title: l.settingsHubOnlyCard,
                subtitle: l.settingsHubOnlyCardHelper,
                onTap: () => onGo(card),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s16),
          Text(
            l.settingsHubOnlyOrHub,
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
          const SizedBox(height: CsSpace.s8),
        ] else
          const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            if (PlatformCaps.current.desktop &&
                canBeHome &&
                feature != HubOnly.awayViewing)
              CsRow(
                key: const Key('needsHub.thisPhone'),
                icon: CsIconsFill.desktop,
                title: l.desktopHubThisComputer,
                subtitle: l.desktopHubSetUpThisHelper,
                onTap: () => onGo(SettingsPaths.hub),
              ),
            CsRow(
              key: const Key('needsHub.computer'),
              icon: CsIconsFill.desktop,
              title: PlatformCaps.current.desktop && canBeHome
                  ? l.desktopHubAnotherComputer
                  : l.settingsHubOnlyComputer,
              subtitle: l.settingsHubOnlyComputerHelper,
              // Its page on mycamstead.com, to email or share (ADR 0103).
              onTap: () => onGo(HubSetupPaths.root),
            ),
            // Away from home, this phone is with its owner: another
            // phone stays home as the hub.
            if (!PlatformCaps.current.desktop &&
                canBeHome &&
                feature != HubOnly.awayViewing)
              CsRow(
                key: const Key('needsHub.thisPhone'),
                icon: CsIconsFill.deviceMobile,
                title: l.commonThisPhone,
                subtitle: l.settingsHubOnlyThisPhoneHelper,
                onTap: () => onGo(SettingsPaths.hub),
              )
            else if (!PlatformCaps.current.desktop ||
                !canBeHome ||
                feature == HubOnly.awayViewing)
              CsRow(
                icon: CsIconsFill.deviceMobile,
                title: l.settingsHubOnlyOldPhone,
                subtitle: l.settingsHubOnlyOldPhoneHelper,
                showChevron: false,
              ),
          ],
        ),
        const SizedBox(height: CsSpace.s8),
        Text(
          l.settingsHubOnlyCamerasStay,
          style: t.text.caption.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('needsHub.pair'),
          label: l.settingsHubOnlyPair,
          onPressed: () => onGo(HubSetupPaths.root),
        ),
      ],
    );
  }
}
