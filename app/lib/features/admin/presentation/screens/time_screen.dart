import 'dart:async';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/features/admin/admin_routes.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_labels.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Time: the camera's clock and how far off it is, its
/// time zone and summer time, how the picture shows them, and its time
/// server (the "On the camera" time section).
class TimeScreen extends StatelessWidget {
  const TimeScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => adminGate(
      context,
      hub,
      title: context.l10n.adminTimeTitle,
      child: BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = CameraTimeCubit(
            hub,
            cameraId,
            timeZone: GetIt.I.isRegistered<LocalTimeZone>()
                ? GetIt.I<LocalTimeZone>()
                : null,
          );
          unawaited(cubit.load());
          return cubit;
        },
        child: const TimeView(),
      ),
    ),
  );
}

class TimeView extends StatelessWidget {
  const TimeView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<CameraTimeCubit, AdminState<CameraTime>>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: showAdminEffect,
        builder: (context, s) {
          final cubit = context.read<CameraTimeCubit>();
          return AdminPage<CameraTime>(
            title: context.l10n.adminTimeTitle,
            keyPrefix: 'time',
            state: s,
            canEdit: cubit.canEdit,
            onReload: () => unawaited(cubit.load()),
            unsupportedIcon: CsIcons.clock,
            body: (t) => _body(context, t, editable: cubit.canEdit && !s.busy),
          );
        },
      );

  List<Widget> _body(
    BuildContext context,
    CameraTime t, {
    required bool editable,
  }) {
    final l = context.l10n;
    final cubit = context.read<CameraTimeCubit>();
    final dst = t.dst;
    final id = cubit.cameraId;
    // Camera time from the hub (ADR 0043): the hub keeps the zone and
    // summer time in step, so they're read only here.
    final follows = t.follows;
    final zoneEditable = editable && follows == null;
    return [
      if (follows != null)
        CsNotice(
          !phoneOnlyActive()
              ? l.timeP2pFollows
              : onThisComputer()
              ? l.desktopTimeFollows
              : l.timeP2pFollowsPhone,
          icon: CsIcons.clock,
        ),
      CsGroup(
        children: [
          CsRow(
            key: const Key('time.clock'),
            icon: CsIcons.clock,
            title: l.adminClock,
            value: clockLabel(t.localTime, t.hourFormat),
            subtitle: driftLabel(l, t.driftSeconds),
            showChevron: false,
          ),
        ],
      ),
      if (cubit.canEdit) ...[
        const SizedBox(height: CsSpace.s12),
        CsButton.secondary(
          key: const Key('time.sync'),
          label: l.adminSyncClock,
          icon: CsIcons.arrowsClockwise,
          onPressed: editable ? () => unawaited(cubit.sync()) : null,
        ),
      ],
      CsSectionHeader(title: l.adminTimeZone),
      CsGroup(
        children: [
          CsRow(
            key: const Key('time.zone'),
            icon: CsIcons.globeHemisphereWest,
            title: l.adminTimeZone,
            value: offsetLabel(t.utcOffsetMinutes),
            subtitle: follows == null
                ? null
                : (follows.state == TimeSyncState.nearest
                      ? l.timeP2pFollowsNearest
                      : follows.timeZone),
            showChevron: zoneEditable,
            onTap: zoneEditable ? () => unawaited(_zone(context, t)) : null,
          ),
          if (dst != null)
            CsSwitchRow(
              key: const Key('time.dst'),
              icon: CsIcons.sun,
              title: l.adminSummerTime,
              subtitle: l.adminSummerTimeRule(
                momentLabel(l, dst.start),
                momentLabel(l, dst.end),
              ),
              value: dst.enabled,
              onChanged: zoneEditable
                  ? (on) => unawaited(cubit.setSummerTime(on: on))
                  : null,
            ),
          if (follows != null)
            CsRow(
              key: const Key('time.hubTime'),
              icon: CsIcons.clock,
              title: l.timeP2pHubTitle,
              onTap: () => unawaited(context.push(AdminPaths.hubTime)),
            ),
        ],
      ),
      if (t.hourFormat != null || t.dateFormats.isNotEmpty) ...[
        CsSectionHeader(title: l.adminDisplay),
        if (t.hourFormat case final hours?) ...[
          CsSegmented<CameraHourFormat>(
            key: const Key('time.hours'),
            segments: [
              CsSegment(
                value: CameraHourFormat.h24,
                label: l.adminHours24,
                key: const Key('time.hours.24'),
              ),
              CsSegment(
                value: CameraHourFormat.h12,
                label: l.adminHours12,
                key: const Key('time.hours.12'),
              ),
            ],
            selected: hours,
            onChanged: (f) {
              if (editable) unawaited(cubit.setHourFormat(f));
            },
          ),
          const SizedBox(height: CsSpace.s12),
        ],
        if (t.dateFormats.isNotEmpty)
          CsGroup(
            children: [
              CsRow(
                key: const Key('time.date'),
                icon: CsIcons.calendarDots,
                title: l.adminDateOrder,
                value: t.dateFormat == null ? null : dateExample(t.dateFormat!),
                showChevron: editable,
                onTap: editable ? () => unawaited(_date(context, t)) : null,
              ),
            ],
          ),
      ],
      const SizedBox(height: CsSpace.s16),
      CsGroup(
        children: [
          CsRow(
            key: const Key('time.server'),
            icon: CsIcons.globe,
            title: l.adminTimeServer,
            value: switch (t.ntp) {
              true => l.adminOn,
              false => l.adminOff,
              null => null,
            },
            onTap: () => unawaited(
              context.push(SettingsPaths.cameraSection(id, 'time')),
            ),
          ),
        ],
      ),
    ];
  }

  Future<void> _zone(BuildContext context, CameraTime t) async {
    final l = context.l10n;
    final cubit = context.read<CameraTimeCubit>();
    final phone = cubit.phoneZone;
    final picked = await showCsSheet<int?>(
      context,
      title: l.adminZoneTitle,
      scrollable: true,
      builder: (ctx) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (phone != null)
            CsGroup(
              children: [
                CsRow(
                  key: const Key('time.zone.phone'),
                  icon: CsIcons.mapPin,
                  title: l.adminZoneThisPhone,
                  subtitle: l.adminZoneThisPhoneHint(phone),
                  onTap: () => Navigator.of(ctx).pop(-100000),
                ),
              ],
            ),
          CsSectionHeader(title: l.adminZoneOffsets),
          CsGroup(
            children: [
              for (final m in offsetChoices(t.offsets))
                CsRow(
                  key: Key('time.zone.offset.$m'),
                  title: offsetLabel(m),
                  showChevron: false,
                  trailing: m == t.utcOffsetMinutes
                      ? const Icon(CsIconsBold.check)
                      : null,
                  onTap: () => Navigator.of(ctx).pop(m),
                ),
            ],
          ),
        ],
      ),
    );
    if (picked == null) return;
    if (picked == -100000) {
      await cubit.usePhoneZone();
    } else if (picked != t.utcOffsetMinutes) {
      await cubit.setOffset(picked);
    }
  }

  Future<void> _date(BuildContext context, CameraTime t) async {
    final l = context.l10n;
    final cubit = context.read<CameraTimeCubit>();
    final picked = await showCsSheet<CameraDateFormat>(
      context,
      title: l.adminDateOrder,
      builder: (ctx) => CsGroup(
        children: [
          for (final f in t.dateFormats)
            CsRow(
              key: Key('time.date.${f.wire}'),
              title: dateExample(f),
              showChevron: false,
              trailing: f == t.dateFormat
                  ? const Icon(CsIconsBold.check)
                  : null,
              onTap: () => Navigator.of(ctx).pop(f),
            ),
        ],
      ),
    );
    if (picked != null) await cubit.setDateFormat(picked);
  }
}
