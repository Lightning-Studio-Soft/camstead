import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_admin.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/cubit/time_p2p_cubits.dart';
import 'package:camstead/features/admin/presentation/screens/hub_time_screen.dart';
import 'package:camstead/features/admin/presentation/screens/network_screen.dart';
import 'package:camstead/features/admin/presentation/screens/time_screen.dart';
import 'package:camstead/features/admin/presentation/screens/users_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

const _ny = LocalTimeZone('America/New_York');

class _SeededHubTime extends HubTimeCubit {
  _SeededHubTime(super.hub, HubTime t) : super(timeZone: _ny) {
    emit(
      HubTimeState(
        loading: false,
        time: t,
        names: {for (final c in DemoHub.cameras(testNow)) c.id: c.name},
        phoneZone: 'America/New_York',
      ),
    );
  }
}

class _SeededTime extends CameraTimeCubit {
  _SeededTime(HubRepository hub, CameraTime t)
    : super(hub, DemoHub.livingId, timeZone: _ny) {
    emit(AdminState(loading: false, value: t));
  }
}

class _SeededNetwork extends NetworkCubit {
  _SeededNetwork(HubRepository hub, NetworkSettings n)
    : super(hub, DemoHub.livingId) {
    emit(AdminState(loading: false, value: n));
  }
}

class _SeededUsers extends CameraUsersCubit {
  _SeededUsers(HubRepository hub, CameraUsers u)
    : super(hub, DemoHub.livingId) {
    emit(AdminState(loading: false, value: u));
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

/// Camera time from the hub and Reolink's cloud connection (2026-10-17,
/// ADR 0043): Settings → Hub → Camera time (on, and with a zone the hub
/// doesn't know yet), a camera's Time page following the hub, the Network
/// page's switch and its confirmation, and Secure with the offer.
void main() {
  final hub = fakeHub();
  final now = testNow;

  screenGolden(
    'time p2p hub time',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      BlocProvider<HubTimeCubit>(
        create: (_) => _SeededHubTime(
          hub,
          HubTime(
            timeZone: 'America/New_York',
            syncCameras: true,
            cameras: [
              CameraTimeSync(
                cameraId: DemoHub.livingId,
                state: TimeSyncState.inStep,
                checkedAt: now,
                changedAt: now,
                nextCheckAt: now.add(const Duration(days: 1)),
              ),
              CameraTimeSync(
                cameraId: DemoHub.doorId,
                state: TimeSyncState.failed,
                error: 'camera_offline',
                checkedAt: now,
                nextCheckAt: now.add(const Duration(minutes: 10)),
              ),
              CameraTimeSync(
                cameraId: DemoHub.yardId,
                state: TimeSyncState.nearest,
                reason: NearestReason.dstStep,
                checkedAt: now,
                nextCheckAt: now.add(const Duration(days: 1)),
              ),
              const CameraTimeSync(
                cameraId: DemoHub.garageId,
                state: TimeSyncState.unsupported,
              ),
            ],
          ),
        ),
        child: const HubTimeView(),
      ),
    ),
  );

  screenGolden(
    'time p2p hub time unknown',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<HubTimeCubit>(
        create: (_) => _SeededHubTime(
          hub,
          HubTime(
            syncCameras: true,
            cameras: [
              CameraTimeSync(
                cameraId: DemoHub.livingId,
                state: TimeSyncState.noZone,
                checkedAt: now,
                nextCheckAt: now.add(const Duration(days: 1)),
              ),
            ],
          ),
        ),
        child: const HubTimeView(),
      ),
    ),
  );

  screenGolden(
    'time p2p camera time follows',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      BlocProvider<CameraTimeCubit>(
        create: (_) => _SeededTime(
          hub,
          demoTime(DemoHub.livingId, now).following(
            const ZoneFollow(
              timeZone: 'America/New_York',
              state: TimeSyncState.inStep,
            ),
          ),
        ),
        child: const TimeView(),
      ),
    ),
  );

  screenGolden(
    'time p2p network cloud',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2900),
      BlocProvider<NetworkCubit>(
        create: (_) =>
            _SeededNetwork(hub, demoNetwork(DemoHub.livingId, '192.168.1.157')),
        child: const NetworkView(),
      ),
    ),
  );

  screenGolden(
    'time p2p cloud on confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) {
          final l = context.l10n;
          return _sheet(
            (l) => l.timeP2pCloudOnTitle,
            CsConfirmBody(
              helper: l.timeP2pCloudOnHelper,
              confirmLabel: l.timeP2pCloudOnAction,
              cancelLabel: l.commonCancel,
              destructive: false,
            ),
          );
        },
      ),
    ),
  );

  screenGolden(
    'time p2p secure cloud',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<CameraUsersCubit>(
        create: (_) => _SeededUsers(hub, demoUsers(DemoHub.livingId)),
        child: const UsersView(),
      ),
    ),
  );
}
