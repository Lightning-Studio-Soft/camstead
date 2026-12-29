import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/cubit/pair_requests_cubit.dart';
import 'package:camstead/features/sharing/presentation/screens/pair_requests_screen.dart';
import 'package:camstead/features/sharing/presentation/widgets/pair_approve_form.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/pairing/pair_flow_fake.dart';
import '../features/pairing/pair_link_test.dart' show link;
import '../features/sharing/pair_requests_cubit_test.dart' show asking;
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededPairing extends PairingCubit {
  _SeededPairing(PairingState s) : super(FakePairFlow()) {
    emit(s);
  }
}

class _SeededRequests extends PairRequestsCubit {
  _SeededRequests(super._hub, PairRequestsState s) : super(clock: testClock) {
    emit(s);
  }
}

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(super._hub, HubSettingsState s) {
    emit(s);
  }
}

/// A link with a home address and one on the owner's VPN.
String linkVpn() => '${link()}&x=100.101.102.103:8443';

/// Access requests (ADR 0107): the asking phone waiting; the owner's
/// Requests in People, the list, and the approve sheet.
String _asked(BuildContext context, PairRequestInfo r) => joinDot([
  timeAgo(
    context.l10n,
    r.requestedAt,
    testNow,
    Localizations.localeOf(context).toString(),
  ),
  if (r.away) context.l10n.pairRequestsAway,
]);

void main() {
  late LocalPrefs prefs;
  final cameras = DemoHub.cameras(testNow);
  final groups = DemoHub.groups();
  final owner = FakeHubRepository(
    clock: testClock,
    bundle: DiskBundle(),
    pairRequests: asking(),
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    GetIt.I.registerSingleton<ScannerBuilder>(
      (context, onCode) => const ScannerUnavailable(),
    );
  });
  tearDownAll(GetIt.I.reset);

  // Ready to scan, with No hub yet? under Paste link.
  screenGolden(
    'pair',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<PairingCubit>(
          create: (_) => _SeededPairing(const PairingState()),
        ),
      ],
      const PairView(),
    ),
    // The scanner's sweep never settles.
    pump: precacheThenPump(8),
  );

  // The person refused the app the camera.
  group('refused', () {
    void scanner(VoidCallback? onAllow) => GetIt.I
      ..registerSingleton<ScannerBuilder>(
        (context, onCode) => ScannerUnavailable(onAllow: onAllow),
      );
    setUp(() async {
      await GetIt.I.unregister<ScannerBuilder>();
      scanner(() {});
    });
    tearDown(() async {
      await GetIt.I.unregister<ScannerBuilder>();
      scanner(null);
    });
    screenGolden(
      'pair camera off',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<PairingCubit>(
            create: (_) => _SeededPairing(const PairingState()),
          ),
        ],
        const PairView(),
      ),
      pump: precacheThenPump(8),
    );
  });

  screenGolden(
    'pair waiting',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<PairingCubit>(
          create: (_) => _SeededPairing(
            PairingState(
              stage: PairStage.waiting,
              hubName: 'Home',
              pending: pendingPair(),
            ),
          ),
        ),
      ],
      const PairView(),
    ),
    // Its spinner never settles.
    pump: precacheThenPump(8),
  );

  screenGolden(
    'pair declined',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<PairingCubit>(
          create: (_) => _SeededPairing(
            const PairingState(
              stage: PairStage.failed,
              hubName: 'Home',
              failure: pairDenied,
            ),
          ),
        ),
      ],
      const PairView(),
    ),
  );

  // A camstead://pair link opened from outside the app on a phone: the hub
  // it names and where, then Pair (2026-12-10).
  final opened = linkVpn();
  screenGolden(
    'pair link confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<PairingCubit>(
          create: (_) => _SeededPairing(
            PairingState(
              stage: PairStage.confirming,
              link: PairLink.parse(opened),
              hubName: 'Home',
            ),
          ),
        ),
      ],
      PairView(initialLink: opened),
    ),
  );

  // The link names a hub this phone has, with another certificate.
  screenGolden(
    'pair link already paired',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<PairingCubit>(
          create: (_) => _SeededPairing(
            PairingState(
              stage: PairStage.failed,
              link: PairLink.parse(opened),
              hubName: 'Home',
              failure: hubPinnedElsewhere,
            ),
          ),
        ),
      ],
      PairView(initialLink: opened),
    ),
  );

  screenGolden(
    'hub settings requests',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1300),
      providers: [
        BlocProvider<HubSettingsCubit>(
          create: (_) => _SeededHubSettings(
            owner,
            HubSettingsState(
              loading: false,
              hub: DemoHub.hub(testNow, cameraCount: 4),
              devices: DemoHub.devices(testNow),
              groups: groups,
              requests: asking(),
            ),
          ),
        ),
      ],
      const HubSettingsView(),
    ),
  );

  screenGolden(
    'pair requests',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<PairRequestsCubit>(
          create: (_) => _SeededRequests(
            owner,
            PairRequestsState(
              loading: false,
              requests: asking(),
              cameras: cameras,
              groups: groups,
            ),
          ),
        ),
      ],
      const PairRequestsView(),
    ),
  );

  // The sheet's content, as it opens over the list: a viewer of two
  // cameras, live view only.
  screenGolden(
    'pair approve',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1900),
      Builder(
        builder: (context) => Scaffold(
          body: SingleChildScrollView(
            child: CsSheet(
              title: context.l10n.pairRequestsApproveTitle('Kid tablet'),
              child: PairApproveForm(
                asked: _asked(context, asking().first),
                draft: const AccessDraft(
                  role: HubRole.viewer,
                  scope: Scope(
                    all: false,
                    cameras: [DemoHub.doorId, DemoHub.yardId],
                  ),
                  permissions: DevicePermissions(history: false),
                ),
                roles: HubRole.owner.grantable,
                cameras: cameras,
                groups: groups,
                now: testNow,
                timeZone: 'Europe/Lisbon',
              ),
            ),
          ),
        ),
      ),
    ),
  );

  // ---- Tablets and desktops (ADR 0108): pages of their own, centered.

  Widget pairing(WideScenario w, PairingState s) => wide(
    spec: w.spec,
    scale: w.scale,
    size: w.size,
    providers: [BlocProvider<PairingCubit>(create: (_) => _SeededPairing(s))],
    const PairView(),
  );

  wideGolden(
    'pair',
    (w) => pairing(w, const PairingState()),
    // The scanner's sweep never settles.
    pump: precacheThenPump(8),
  );
  wideGolden(
    'pair waiting',
    (w) => pairing(
      w,
      PairingState(
        stage: PairStage.waiting,
        hubName: 'Home',
        pending: pendingPair(),
      ),
    ),
    pump: precacheThenPump(8),
  );

  // The approve sheet over the requests, as wide as a sheet gets (640).
  wideGolden(
    'pair approve',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      Builder(
        builder: (context) {
          final t = context.cs;
          return Scaffold(
            body: Stack(
              fit: StackFit.expand,
              children: [
                BlocProvider<PairRequestsCubit>(
                  create: (_) => _SeededRequests(
                    owner,
                    PairRequestsState(
                      loading: false,
                      requests: asking(),
                      cameras: cameras,
                      groups: groups,
                    ),
                  ),
                  child: const PairRequestsView(),
                ),
                ColoredBox(color: t.colors.scrim.withValues(alpha: 0.45)),
                Align(
                  alignment: Alignment.bottomCenter,
                  child: ConstrainedBox(
                    constraints: BoxConstraints(
                      maxWidth: 640,
                      maxHeight: MediaQuery.sizeOf(context).height * 0.9,
                    ),
                    child: Material(
                      color: t.colors.surfaceRaised,
                      shape: RoundedRectangleBorder(
                        borderRadius: t.radii.sheetTopBr,
                      ),
                      child: SingleChildScrollView(
                        padding: const EdgeInsets.only(top: CsSpace.s24),
                        child: CsSheet(
                          title: context.l10n.pairRequestsApproveTitle(
                            'Kid tablet',
                          ),
                          child: PairApproveForm(
                            asked: _asked(context, asking().first),
                            draft: const AccessDraft(
                              role: HubRole.viewer,
                              scope: Scope(
                                all: false,
                                cameras: [DemoHub.doorId, DemoHub.yardId],
                              ),
                              permissions: DevicePermissions(history: false),
                            ),
                            roles: HubRole.owner.grantable,
                            cameras: cameras,
                            groups: groups,
                            now: testNow,
                            timeZone: 'Europe/Lisbon',
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          );
        },
      ),
    ),
  );
}
