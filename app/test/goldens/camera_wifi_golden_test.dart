import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_admin.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_wifi.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/screens/network_screen.dart';
import 'package:camstead/features/camera_wifi/presentation/cubit/camera_wifi_cubit.dart';
import 'package:camstead/features/camera_wifi/presentation/screens/camera_wifi_screen.dart';
import 'package:camstead/features/camera_wifi/presentation/widgets/camera_wifi_widgets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _Seeded extends CameraWifiCubit {
  _Seeded(HubRepository hub, CameraWifiState s)
    : super(hub, DemoHub.livingId, pollEvery: null) {
    emit(s);
  }
}

class _SeededNetwork extends NetworkCubit {
  _SeededNetwork(HubRepository hub, NetworkSettings n)
    : super(hub, DemoHub.livingId) {
    emit(AdminState(loading: false, value: n));
  }
}

/// A sheet as it sits over a screen.
Widget _sheet(String Function(AppLocalizations l) title, Widget child) =>
    Builder(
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
                child: CsSheet(title: title(context.l10n), child: child),
              ),
            ),
          ),
        );
      },
    );

/// The camera's Wi-Fi (2026-10-18, ADR 0045): the page on Wi-Fi, a switch
/// going and how it ended (joined, lost), a camera on its cable as an
/// admin sees it, the networks it sees, the password form, the
/// confirmation, and the Network page's row.
void main() {
  final owner = fakeHub();
  final admin = fakeHub(role: HubRole.admin);
  final now = testNow;

  Widget page(HubRepository hub, CameraWifiState s) =>
      BlocProvider<CameraWifiCubit>(
        create: (_) => _Seeded(hub, s),
        child: const CameraWifiView(),
      );

  screenGolden(
    'camera wifi',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page(owner, CameraWifiState(loading: false, wifi: demoWifi())),
    ),
  );

  screenGolden(
    'camera wifi switching',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page(
        owner,
        CameraWifiState(
          loading: false,
          wifi: demoWifi().copyWith(
            clearSignal: true,
            change: WifiChangeStatus(
              state: WifiChangeState.switching,
              ssid: 'Home-5G',
              since: now,
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'camera wifi joined',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page(
        owner,
        CameraWifiState(
          loading: false,
          wifi: demoWifi(ssid: 'Home-5G').copyWith(
            change: WifiChangeStatus(
              state: WifiChangeState.joined,
              ssid: 'Home-5G',
              since: now,
              address: '192.168.1.60',
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'camera wifi lost',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page(
        owner,
        CameraWifiState(
          loading: false,
          wifi: demoWifi().copyWith(
            clearSignal: true,
            change: WifiChangeStatus(
              state: WifiChangeState.lost,
              ssid: 'Garden',
              since: now,
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'camera wifi cable admin',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      page(
        admin,
        const CameraWifiState(
          loading: false,
          wifi: CameraWifi(
            revision: 'r',
            ssid: 'Home',
            link: WifiLink.lan,
            canTest: true,
            canScan: true,
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'camera wifi networks',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _sheet(
        (l) => l.cameraWifiPickTitle,
        WifiNetworkList(
          current: 'Home',
          networks: demoWifiNetworks.networks,
          scanning: false,
          onPick: (_) {},
        ),
      ),
    ),
  );

  screenGolden(
    'camera wifi join',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _sheet(
        (l) => l.cameraWifiJoinTitle,
        const WifiJoinForm(
          network: WifiNetwork(ssid: 'Home-5G', bars: 4, secured: true),
          autofocus: false,
        ),
      ),
    ),
  );

  screenGolden(
    'camera wifi confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) {
          final l = context.l10n;
          return _sheet(
            (l) => l.cameraWifiConfirmTitle,
            CsConfirmBody(
              helper: l.cameraWifiConfirmHelper,
              confirmLabel: l.cameraWifiConfirmAction,
              cancelLabel: l.commonCancel,
              destructive: false,
            ),
          );
        },
      ),
    ),
  );

  screenGolden(
    'camera wifi network row',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<NetworkCubit>(
        create: (_) => _SeededNetwork(
          owner,
          demoNetwork(DemoHub.livingId, '192.168.1.157'),
        ),
        child: NetworkView(onWifi: () {}),
      ),
    ),
  );
}
