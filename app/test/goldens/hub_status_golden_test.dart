import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_status.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/widgets/hub_status.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/settings/hub_status_widgets_test.dart' show StatusHub;
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// The connection status (ADR 0121): the Settings row and Settings → Hub's
/// first row in each state, the Cameras pill, and the sheet.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  final seen = testNow.subtract(const Duration(minutes: 5));
  final states = [
    const HubStatus(HubReach.home),
    const HubStatus(HubReach.away),
    const HubStatus(HubReach.vpn),
    const HubStatus(HubReach.connecting),
    HubStatus(HubReach.unreachable, lastSeen: seen),
    const HubStatus(HubReach.signedOut),
  ];

  Widget page(List<Widget> children) => Scaffold(
    body: SafeArea(
      child: ListView(
        padding: const EdgeInsets.all(CsSpace.screen),
        children: children,
      ),
    ),
  );

  screenGolden(
    'hub status settings rows',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page([
        for (final s in states) ...[
          CsGroup(
            children: [SettingsHubRow(status: s, name: 'Home', onTap: () {})],
          ),
          const SizedBox(height: CsSpace.s12),
        ],
        CsGroup(
          children: [
            SettingsHubRow(
              status: null,
              name: 'Home',
              demo: true,
              onTap: () {},
            ),
          ],
        ),
      ]),
    ),
  );

  StatusHub hubIn(HubLink link, {HubRoute route = HubRoute.lan}) =>
      StatusHub(link: link, reach: route)..lastSeen = seen;

  screenGolden(
    'hub status hub rows',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page([
        HubStatusRow(hub: hubIn(HubLink.online)),
        HubStatusRow(hub: hubIn(HubLink.online, route: HubRoute.relay)),
        HubStatusRow(hub: hubIn(HubLink.connecting)),
        HubStatusRow(hub: hubIn(HubLink.offline)),
        HubStatusRow(hub: hubIn(HubLink.unauthorized)),
        CsGroup(
          children: [
            Builder(
              builder: (context) => HubNeededRow(
                hub: hubIn(HubLink.offline),
                icon: CsIconsFill.cloudArrowUp,
                title: context.l10n.homesBackup,
              ),
            ),
          ],
        ),
      ]),
    ),
  );

  screenGolden(
    'hub status pills',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page([
        for (final s in states) ...[
          Row(
            children: [
              Flexible(
                child: Builder(
                  builder: (context) => Text(
                    context.l10n.navCameras,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: context.cs.text.display,
                  ),
                ),
              ),
              const SizedBox(width: CsSpace.s8),
              HubStatusPill(status: s, onTap: () {}),
            ],
          ),
          const SizedBox(height: CsSpace.s16),
        ],
      ]),
    ),
  );

  Widget sheet(HubStatus status, HubWhy? why) => Builder(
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
                child: HubStatusBody(
                  status: status,
                  why: why,
                  now: testNow,
                  onRetry: () {},
                ),
              ),
            ),
          ),
        ),
      );
    },
  );

  screenGolden(
    'hub status sheet cant reach',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      sheet(HubStatus(HubReach.unreachable, lastSeen: seen), HubWhy.homeOnly),
    ),
  );

  screenGolden(
    'hub status sheet away',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      sheet(const HubStatus(HubReach.away), null),
    ),
  );
}
