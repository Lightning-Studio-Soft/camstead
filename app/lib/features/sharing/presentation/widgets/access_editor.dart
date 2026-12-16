import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/widgets/role_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:intl/intl.dart';

/// A row with a check mark when [selected] (single or multiple choice).
class CheckRow extends StatelessWidget {
  const CheckRow({
    required this.title,
    required this.selected,
    required this.onTap,
    this.icon,
    this.subtitle,
    super.key,
  });

  final String title;
  final bool selected;
  final VoidCallback? onTap;
  final IconData? icon;
  final String? subtitle;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Semantics(
      selected: selected,
      child: CsRow(
        icon: icon,
        title: title,
        subtitle: subtitle,
        showChevron: false,
        trailing: AnimatedSwitcher(
          duration: CsMotion.of(context, CsMotion.fast),
          child: selected
              ? Icon(
                  CsIconsFill.checkCircle,
                  key: const ValueKey('on'),
                  color: t.colors.primary,
                )
              : Icon(
                  CsIcons.circle,
                  key: const ValueKey('off'),
                  color: t.colors.inkMuted,
                ),
        ),
        onTap: onTap,
      ),
    );
  }
}

/// One camera under "By camera" (ADR 0046): its name, then Live and
/// History. The last one on can't go off.
class CameraAccessRow extends StatelessWidget {
  const CameraAccessRow({
    required this.camera,
    required this.permissions,
    required this.onChanged,
    super.key,
  });

  final Camera camera;
  final DevicePermissions permissions;

  /// Null: read only.
  final ValueChanged<DevicePermissions>? onChanged;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final p = permissions;
    final change = onChanged;
    VoidCallback? toggle(DevicePermissions next) =>
        change == null || next.isNone ? null : () => change(next);
    return CsRow(
      icon: CsIconsFill.videoCamera,
      title: camera.name,
      showChevron: false,
      below: Wrap(
        spacing: CsSpace.s8,
        runSpacing: CsSpace.s8,
        children: [
          CsChip(
            key: Key('access.camera.${camera.id}.live'),
            icon: p.live ? CsIconsFill.checkCircle : CsIcons.circle,
            label: l.perCameraLive,
            selected: p.live,
            onTap: toggle(p.copyWith(live: !p.live)),
          ),
          CsChip(
            key: Key('access.camera.${camera.id}.history'),
            icon: p.history ? CsIconsFill.checkCircle : CsIcons.circle,
            label: l.perCameraHistory,
            selected: p.history,
            onTap: toggle(p.copyWith(history: !p.history)),
          ),
        ],
      ),
    );
  }
}

/// Role, cameras and guest access, for an invite or a person (ADR 0009).
class AccessEditor extends StatelessWidget {
  const AccessEditor({
    required this.draft,
    required this.roles,
    required this.cameras,
    required this.groups,
    required this.now,
    required this.timeZone,
    required this.onChanged,
    this.enabled = true,
    this.onChooseCameras,
    this.camerasOnly = false,
    super.key,
  });

  final AccessDraft draft;

  /// The roles the editing phone may give.
  final List<HubRole> roles;
  final List<Camera> cameras;
  final List<Group> groups;
  final DateTime now;

  /// For new guest hours (the phone's IANA zone).
  final String timeZone;
  final ValueChanged<AccessDraft> onChanged;
  final bool enabled;

  /// When set, the cameras and what they can see sit behind one
  /// "Choose cameras" row that calls this (an invite, finding 27);
  /// otherwise they are shown in full.
  final VoidCallback? onChooseCameras;

  /// Only the cameras and what they can see: the page behind
  /// [onChooseCameras].
  final bool camerasOnly;

  Future<void> _pickEnd(BuildContext context, GuestAccess guest) async {
    final local = guest.until.toLocal();
    final today = DateTime(now.year, now.month, now.day);
    final picked = await showDatePicker(
      context: context,
      initialDate: local.isBefore(today) ? today : local,
      firstDate: today,
      lastDate: today.add(const Duration(days: 365)),
    );
    if (picked == null) return;
    onChanged(draft.withEnd(picked));
  }

  /// A day, a week, or a date from the picker (ADR 0042).
  void _setLasts(BuildContext context, GuestAccess guest, GuestLasts lasts) {
    if (lasts == GuestLasts.date) {
      unawaited(_pickEnd(context, guest));
      return;
    }
    onChanged(draft.withLasts(lasts, now));
  }

  Future<void> _pickTime(
    BuildContext context,
    GuestAccess guest, {
    required bool start,
  }) async {
    final hours = guest.hours!;
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? hours.start : hours.end),
    );
    if (picked == null) return;
    final hm = formatHm(picked);
    onChanged(
      draft.withGuest(
        guest.copyWith(
          hours: start ? hours.copyWith(start: hm) : hours.copyWith(end: hm),
        ),
      ),
    );
  }

  void _toggleDay(GuestAccess guest, Weekday d) {
    final hours = guest.hours!;
    final days = {...hours.days};
    if (!days.remove(d)) days.add(d);
    onChanged(
      draft.withGuest(
        guest.copyWith(
          hours: hours.copyWith(
            days: Weekday.values.where(days.contains).toList(),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final guest = draft.guest;
    final scope = draft.scope;
    VoidCallback? when(VoidCallback f) => enabled ? f : null;
    // Per camera (ADR 0046): the cameras picked, each with its own, when
    // there's more than one or one has its own.
    final picked = [
      for (final c in cameras)
        if (scope.sees(c.id, groups)) c,
    ];
    final ownOnes = draft.cameraPermissionsIn(groups);
    final byCamera =
        draft.pickPermissions && (picked.length > 1 || ownOnes.isNotEmpty);
    // An invite shows a row for the cameras (finding 27); its page shows
    // them in full.
    final choose = camerasOnly || !(draft.pickCameras || draft.pickPermissions)
        ? null
        : onChooseCameras;
    final inFull = camerasOnly || onChooseCameras == null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!camerasOnly) ...[
          CsSectionHeader(title: l.sharingRole),
          CsGroup(
            children: [
              for (final r in roles)
                CheckRow(
                  key: Key('access.role.${r.name}'),
                  icon: roleIcon(r),
                  title: roleLabel(l, r),
                  subtitle: roleHelper(l, r),
                  selected: draft.role == r,
                  onTap: when(() => onChanged(draft.withRole(r, now))),
                ),
            ],
          ),
        ],
        if (choose != null) ...[
          CsSectionHeader(title: l.sharingCameras),
          CsGroup(
            children: [
              CsRow(
                key: const Key('access.chooseCameras'),
                icon: CsIconsFill.videoCamera,
                title: l.sharingChooseCameras,
                // One camera by its name (a camera page's Share starts there).
                value: scope.all
                    ? l.sharingAllCameras
                    : picked.length == 1
                    ? picked.single.name
                    : l.sharingScopeCount(picked.length),
                onTap: when(choose),
              ),
            ],
          ),
          if (scope.isEmpty) CsFootnote(l.sharingNothingPicked),
        ],
        if (inFull && draft.pickCameras) ...[
          CsSectionHeader(title: l.sharingCameras),
          CsGroup(
            children: [
              CsSwitchRow(
                key: const Key('access.all'),
                icon: CsIconsFill.squaresFour,
                title: l.sharingAllCameras,
                subtitle: l.sharingAllCamerasHelper,
                value: scope.all,
                onChanged: enabled
                    ? (v) => onChanged(draft.withAll(all: v))
                    : null,
              ),
            ],
          ),
          if (!scope.all) ...[
            if (groups.isNotEmpty) ...[
              CsSectionHeader(title: l.sharingGroups),
              CsGroup(
                children: [
                  for (final g in groups)
                    CheckRow(
                      key: Key('access.group.${g.id}'),
                      icon: CsIconsFill.folders,
                      title: g.name,
                      subtitle: l.sharingScopeCount(g.cameraIds.length),
                      selected: scope.groups.contains(g.id),
                      onTap: when(() => onChanged(draft.toggleGroup(g.id))),
                    ),
                ],
              ),
            ],
            CsSectionHeader(
              title: groups.isEmpty ? l.sharingCameras : l.sharingOtherCameras,
            ),
            CsGroup(
              children: [
                for (final c in cameras)
                  CheckRow(
                    key: Key('access.camera.${c.id}'),
                    icon: CsIconsFill.videoCamera,
                    title: c.name,
                    selected:
                        scope.cameras.contains(c.id) ||
                        scope.sees(c.id, groups),
                    onTap:
                        scope.groups.any(
                          (id) => groups.any(
                            (g) => g.id == id && g.cameraIds.contains(c.id),
                          ),
                        )
                        // Already shared through a picked group.
                        ? null
                        : when(() => onChanged(draft.toggleCamera(c.id))),
                  ),
              ],
            ),
            CsFootnote(
              scope.isEmpty ? l.sharingNothingPicked : l.sharingPickHelper,
            ),
          ],
        ],
        // ---- share device v2 (2026-10-17, ADR 0042): live view, history.
        if (inFull && draft.pickPermissions) ...[
          CsSectionHeader(title: l.shareDeviceCanSee),
          CsGroup(
            children: [
              CsSwitchRow(
                key: const Key('access.live'),
                icon: CsIconsFill.videoCamera,
                title: l.shareDeviceLive,
                subtitle: l.shareDeviceLiveHint,
                value: draft.permissions.live,
                // One of them stays on.
                onChanged: enabled && draft.permissions.history
                    ? (v) => onChanged(
                        draft.withPermissions(
                          draft.permissions.copyWith(live: v),
                        ),
                      )
                    : null,
              ),
              CsSwitchRow(
                key: const Key('access.history'),
                icon: CsIconsFill.clockCounterClockwise,
                title: l.shareDeviceHistory,
                subtitle: l.shareDeviceHistoryHint,
                value: draft.permissions.history,
                onChanged: enabled && draft.permissions.live
                    ? (v) => onChanged(
                        draft.withPermissions(
                          draft.permissions.copyWith(history: v),
                        ),
                      )
                    : null,
              ),
            ],
          ),
          if (!draft.permissions.isFull && ownOnes.isEmpty)
            CsFootnote(
              draft.permissions.live
                  ? l.shareDeviceLiveOnlyHelper
                  : l.shareDeviceHistoryOnlyHelper,
              key: const Key('access.permissionsNote'),
            ),
        ],
        if (inFull && byCamera) ...[
          CsSectionHeader(title: l.perCameraTitle),
          CsGroup(
            key: const Key('access.byCamera'),
            children: [
              for (final c in picked)
                CameraAccessRow(
                  key: Key('access.cameraAccess.${c.id}'),
                  camera: c,
                  permissions: draft.permissionsOn(c.id),
                  onChanged: enabled
                      ? (p) => onChanged(draft.withCameraPermissions(c.id, p))
                      : null,
                ),
            ],
          ),
          // Groups and every camera take in cameras added later.
          if (scope.all || scope.groups.isNotEmpty)
            CsFootnote(
              l.perCameraNewCameras,
              key: const Key('access.newCameras'),
            ),
        ],
        if (!camerasOnly && guest != null) ...[
          CsSectionHeader(title: l.sharingGuest),
          CsSegmented<GuestLasts>(
            key: const Key('access.lasts'),
            segments: [
              for (final g in GuestLasts.values)
                CsSegment(
                  value: g,
                  key: Key('access.lasts.${g.name}'),
                  label: switch (g) {
                    GuestLasts.day => l.shareDeviceDay,
                    GuestLasts.week => l.shareDeviceWeek,
                    GuestLasts.date => l.shareDevicePickDate,
                  },
                ),
            ],
            selected: draft.lasts,
            onChanged: (g) {
              if (enabled) _setLasts(context, guest, g);
            },
          ),
          CsFootnote(
            l.shareDeviceEndsHelper,
            key: const Key('access.endsHelper'),
          ),
          const SizedBox(height: CsSpace.s12),
          CsGroup(
            children: [
              CsRow(
                key: const Key('access.guestEnds'),
                icon: CsIconsFill.calendarX,
                title: l.sharingGuestEnds,
                value: DateFormat.MMMd(locale)
                    .add_jm()
                    .format(guest.until.toLocal()),
                onTap: when(() => unawaited(_pickEnd(context, guest))),
              ),
              CsSwitchRow(
                key: const Key('access.guestHours'),
                icon: CsIconsFill.clockUser,
                title: l.sharingGuestHours,
                subtitle: l.sharingGuestHoursHelper,
                value: guest.hours != null,
                onChanged: enabled
                    ? (v) => onChanged(
                        draft.withGuest(
                          v
                              ? guest.copyWith(
                                  hours: AccessDraft.freshHours(timeZone),
                                )
                              : guest.copyWith(clearHours: true),
                        ),
                      )
                    : null,
              ),
            ],
          ),
          if (guest.hours case final hours?) ...[
            const SizedBox(height: CsSpace.s16),
            Text(l.sharingGuestDays, style: t.text.caption),
            const SizedBox(height: CsSpace.s8),
            Wrap(
              spacing: CsSpace.s8,
              runSpacing: CsSpace.s8,
              children: [
                for (final d in Weekday.values)
                  CsChip(
                    key: Key('access.day.${d.name}'),
                    label: weekdayShort(d, locale),
                    selected: hours.days.contains(d),
                    onTap: when(() => _toggleDay(guest, d)),
                  ),
              ],
            ),
            const SizedBox(height: CsSpace.s16),
            CsGroup(
              children: [
                CsRow(
                  key: const Key('access.guestFrom'),
                  icon: CsIconsFill.clock,
                  title: l.sharingGuestFrom,
                  value: hmLabel(hours.start, locale),
                  onTap: when(
                    () => unawaited(_pickTime(context, guest, start: true)),
                  ),
                ),
                CsRow(
                  key: const Key('access.guestTo'),
                  icon: CsIconsFill.clockCountdown,
                  title: l.sharingGuestTo,
                  value: hmLabel(hours.end, locale),
                  onTap: when(
                    () => unawaited(_pickTime(context, guest, start: false)),
                  ),
                ),
              ],
            ),
          ],
        ],
      ],
    );
  }
}
