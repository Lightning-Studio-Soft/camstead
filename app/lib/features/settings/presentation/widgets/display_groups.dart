import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// The camera's picture and video settings (the `display` section,
/// contracts/hub-api.md, 2026-10-17): its fields under a header each, a
/// resolution as "2880 × 1616", and a new resolution asked first.

/// The groups of the `display` section, in the page's order.
enum DisplayGroup { hd, sd, picture, image, overlay }

const _picture = {'brightness', 'contrast', 'saturation', 'sharpness', 'hue'};
const _overlay = {
  'showName',
  'overlayName',
  'namePosition',
  'showTime',
  'timePosition',
  'watermark',
};

/// Each stream's own (`hd…`, `sd…`), the picture's, the overlays'; the
/// image processor has the rest (day and night … steady frame rate).
DisplayGroup displayGroupOf(String id) {
  if (_picture.contains(id)) return DisplayGroup.picture;
  if (_overlay.contains(id)) return DisplayGroup.overlay;
  if (RegExp('^hd[A-Z]').hasMatch(id)) return DisplayGroup.hd;
  if (RegExp('^sd[A-Z]').hasMatch(id)) return DisplayGroup.sd;
  return DisplayGroup.image;
}

/// [fields] by group, in the hub's order within each; empty groups left
/// out.
List<(DisplayGroup, List<CameraSetting>)> displayGroups(
  List<CameraSetting> fields,
) => [
  for (final g in DisplayGroup.values)
    if (fields.where((f) => displayGroupOf(f.id) == g).toList() case final list
        when list.isNotEmpty)
      (g, list),
];

String displayGroupLabel(AppLocalizations l, DisplayGroup g) => switch (g) {
  DisplayGroup.hd => l.displayGroupHd,
  DisplayGroup.sd => l.displayGroupSd,
  DisplayGroup.picture => l.displayGroupPicture,
  DisplayGroup.image => l.displayGroupImage,
  DisplayGroup.overlay => l.displayGroupOverlay,
};

/// A resolution field: a new one restarts the streams.
bool isResolution(String id) => id == 'hdResolution' || id == 'sdResolution';

/// "2880 × 1616" for the wire's `2880*1616`, "2 seconds" for a keyframe
/// interval; null for everything else.
String? displayValue(AppLocalizations l, CameraSetting field) {
  final v = field.value;
  if (isResolution(field.id) && v is String) {
    final parts = v.split('*');
    return parts.length == 2
        ? l.displayResolution(parts[0].trim(), parts[1].trim())
        : v;
  }
  if ((field.id == 'hdKeyframe' || field.id == 'sdKeyframe') && v is num) {
    return l.settingsValueSeconds(v.toString());
  }
  return null;
}

/// Asks before a new resolution: live video and recordings restart.
/// True to go on (and for any other change).
Future<bool> confirmDisplayChange(
  BuildContext context,
  CameraSetting field,
  Object? next,
) async {
  if (!isResolution(field.id) || next == field.value) return true;
  final l = context.l10n;
  return await showCsConfirm(
    context,
    title: l.displayResolutionConfirm,
    helper: l.displayResolutionConfirmHelper,
    confirmLabel: l.displayResolutionChange,
    cancelLabel: l.commonCancel,
    destructive: false,
    confirmKey: const Key('display.resolution.confirm'),
  );
}
