import 'dart:async';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/features/admin/admin_routes.dart';
import 'package:camstead/features/admin/presentation/cubit/time_p2p_cubits.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Settings → Hub → Camera time (ADR 0043): cameras follow the hub's time
/// zone, summer time and clock, on by default. Owners switch it and set
/// the hub's zone from their phone; admins read.
class HubTimeScreen extends StatelessWidget {
  const HubTimeScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => adminGate(
      context,
      hub,
      title: context.l10n.timeP2pHubTitle,
      child: BlocProvider(
        create: (_) {
          final cubit = GetIt.I<HubTimeCubit>(param1: hub);
          unawaited(cubit.load());
          return cubit;
        },
        child: const HubTimeView(),
      ),
    ),
  );
}

/// The state's one word for a camera.
String syncStateLabel(AppLocalizations l, TimeSyncState s) => switch (s) {
  TimeSyncState.inStep => l.timeP2pInStep,
  TimeSyncState.nearest => l.timeP2pNearest,
  TimeSyncState.pending || TimeSyncState.unknown => l.timeP2pPending,
  TimeSyncState.noZone => l.timeP2pNoZone,
  TimeSyncState.failed => l.timeP2pFailed,
  TimeSyncState.unsupported => l.timeP2pUnsupported,
};

/// Why a camera has only the zone's offset now.
String nearestLabel(AppLocalizations l, NearestReason? r) => switch (r) {
  NearestReason.noDst => l.timeP2pReasonNoDst,
  NearestReason.dstStep => l.timeP2pReasonDstStep,
  NearestReason.offsetRange => l.timeP2pReasonOffsetRange,
  NearestReason.irregular ||
  NearestReason.unknown ||
  null => l.timeP2pReasonIrregular,
};

/// One line under a camera: why it isn't simply on time.
String? syncLine(AppLocalizations l, CameraTimeSync c) => switch (c.state) {
  TimeSyncState.nearest => nearestLabel(l, c.reason),
  TimeSyncState.failed => switch (c.error) {
    'camera_offline' => l.timeP2pErrorOffline,
    'busy' => l.timeP2pErrorBusy,
    _ => l.timeP2pErrorOther,
  },
  _ => null,
};

class HubTimeView extends StatelessWidget {
  const HubTimeView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<HubTimeCubit, HubTimeState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) => switch (s.effect) {
          HubTimeEffect.saved => CsToast.show(
            context,
            context.l10n.timeP2pSaved,
            kind: CsToastKind.success,
          ),
          HubTimeEffect.failed => showAdminFailure(context, s.failure),
          null => null,
        },
        builder: (context, s) {
          final l = context.l10n;
          final t = context.cs;
          final cubit = context.read<HubTimeCubit>();
          final time = s.time;
          final parts = <Widget>[
            if (!cubit.canEdit) CsNotice(l.adminOwnerOnly),
            if (time != null) ..._body(context, s, time),
          ];
          return Scaffold(
            appBar: CsAppBar(
              title: Text(l.timeP2pHubTitle),
              actions: [
                IconButton(
                  key: const Key('hubTime.reload'),
                  tooltip: l.commonRetry,
                  icon: const Icon(CsIcons.arrowClockwise),
                  onPressed: s.busy || s.loading
                      ? null
                      : () => unawaited(cubit.load()),
                ),
              ],
            ),
            body: ListView(
              key: const Key('hubTime.list'),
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
                if (time == null && s.loading)
                  CsSkeleton(height: 240, radius: t.radii.cardBr)
                else if (s.unsupported)
                  CsEmptyState(
                    key: const Key('hubTime.unsupported'),
                    icon: CsIcons.clock,
                    title: l.adminUnsupported,
                  )
                else if (time == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: adminFailureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else
                  for (final (i, w) in parts.indexed)
                    CsEntrance(index: i, child: w),
              ],
            ),
          );
        },
      );

  List<Widget> _body(BuildContext context, HubTimeState s, HubTime time) {
    final l = context.l10n;
    final cubit = context.read<HubTimeCubit>();
    final edit = cubit.canEdit && !s.busy;
    final phone = s.phoneZone;
    final canUsePhone =
        edit && phone != null && phone.isNotEmpty && phone != time.timeZone;
    // Phone only: the hub is this phone's own, and so is its zone.
    final onPhone = phoneOnlyActive();
    return [
      CsGroup(
        children: [
          CsSwitchRow(
            key: const Key('hubTime.sync'),
            icon: CsIcons.clock,
            title: !onPhone
                ? l.timeP2pSync
                : onThisComputer()
                ? l.desktopTimeSync
                : l.timeP2pSyncPhone,
            subtitle: l.timeP2pSyncHint,
            value: time.syncCameras,
            onChanged: edit ? (on) => unawaited(cubit.setSync(on: on)) : null,
          ),
          CsRow(
            key: const Key('hubTime.zone'),
            icon: CsIcons.globeHemisphereWest,
            title: onPhone ? l.adminTimeZone : l.timeP2pZone,
            value: time.timeZone ?? l.timeP2pZoneUnset,
            subtitle: time.timeZone == null ? l.timeP2pZoneUnsetHint : null,
            showChevron: canUsePhone,
            onTap: canUsePhone ? () => unawaited(_zone(context, phone)) : null,
          ),
        ],
      ),
      if (time.syncCameras && time.cameras.isNotEmpty) ...[
        CsSectionHeader(title: l.timeP2pCameras),
        CsGroup(
          key: const Key('hubTime.cameras'),
          children: [
            for (final c in time.cameras)
              CsRow(
                key: Key('hubTime.camera.${c.cameraId}'),
                icon: CsIcons.videoCamera,
                title: s.names[c.cameraId] ?? c.cameraId,
                value: syncStateLabel(l, c.state),
                subtitle: syncLine(l, c),
                showChevron: c.state != TimeSyncState.unsupported,
                onTap: c.state == TimeSyncState.unsupported
                    ? null
                    : () =>
                          unawaited(context.push(AdminPaths.time(c.cameraId))),
              ),
          ],
        ),
      ],
      CsFootnote(time.syncCameras ? l.timeP2pFootnote : l.timeP2pOffFootnote),
    ];
  }

  Future<void> _zone(BuildContext context, String phone) async {
    final l = context.l10n;
    final cubit = context.read<HubTimeCubit>();
    final picked = await showCsSheet<bool>(
      context,
      title: phoneOnlyActive() ? l.adminTimeZone : l.timeP2pZone,
      builder: (ctx) => CsGroup(
        children: [
          CsRow(
            key: const Key('hubTime.zone.phone'),
            icon: CsIcons.mapPin,
            title: l.adminZoneThisPhone,
            subtitle: l.adminZoneThisPhoneHint(phone),
            onTap: () => Navigator.of(ctx).pop(true),
          ),
        ],
      ),
    );
    if (picked ?? false) await cubit.usePhoneZone();
  }
}
