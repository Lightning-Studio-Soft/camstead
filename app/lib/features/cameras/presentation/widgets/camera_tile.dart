import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_picture.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// One camera on the Cameras tab, in the user's layout ([GridLayout]) with
/// the overlays they chose ([TileOverlays]).
class CameraTile extends StatelessWidget {
  const CameraTile({
    required this.camera,
    required this.bytes,
    required this.snapshotAt,
    required this.layout,
    required this.overlays,
    required this.now,
    this.onTap,
    this.onLongPress,
    this.away = false,
    this.selected = false,
    super.key,
  });

  final Camera camera;
  final Uint8List? bytes;
  final DateTime? snapshotAt;
  final GridLayout layout;
  final TileOverlays overlays;
  final DateTime now;
  final VoidCallback? onTap;

  /// Owners and admins: rename, group, settings (and anyone: settings).
  final VoidCallback? onLongPress;

  /// Phone only, away from the home's Wi-Fi (ADR 0048): a camera that
  /// doesn't answer is out of this phone's reach, not offline.
  final bool away;

  /// Live beside the list (two panes, ADR 0108): ringed in the primary.
  final bool selected;

  /// What the tile says of a camera that isn't online (null: online).
  String? _down(AppLocalizations l) => switch (camera.status) {
    // A new certificate stops its video, whatever else answers (ADR 0055).
    _ when camera.certificateChanged != null => l.cameraCertificateChanged,
    CameraStatus.online => null,
    CameraStatus.authFailed => authFailedLabel(l, camera),
    CameraStatus.privacy => l.camerasPrivacy,
    CameraStatus.offline ||
    CameraStatus.connecting when away => l.networkOutOfReach,
    CameraStatus.connecting => l.camerasConnecting,
    CameraStatus.offline => l.camerasOffline,
  };

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final semantics = [
      camera.name,
      ?_down(l),
      for (final k in camera.activeKinds) kindLabel(l, k),
    ].join(', ');
    return CsPressable(
      key: Key('camera.${camera.id}'),
      onTap: onTap,
      onLongPress: onLongPress,
      pressedScale: 0.97,
      semanticsLabel: semantics,
      borderRadius: layout == GridLayout.list
          ? context.cs.radii.cardBr
          : context.cs.radii.tileBr,
      child: Semantics(
        selected: selected ? true : null,
        child: ExcludeSemantics(
          child: layout == GridLayout.list ? _row(context) : _tile(context),
        ),
      ),
    );
  }

  /// The selected tile's ring.
  BoxDecoration? _ring(CsTokens t, BorderRadius radius) => selected
      ? BoxDecoration(
          borderRadius: radius,
          border: Border.all(color: t.colors.primary, width: 3),
        )
      : null;

  Widget _picture({bool compact = false}) => Hero(
    tag: cameraHeroTag(camera.id),
    child: CameraPicture(
      camera: camera,
      bytes: bytes,
      version: snapshotAt,
      compact: compact,
      away: away,
    ),
  );

  Widget _tile(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final large = layout == GridLayout.large;
    final online = camera.isOnline;
    final showScrim =
        online && bytes != null && (overlays.name || overlays.timestamp);
    final at = snapshotAt;
    return Container(
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        color: c.surface,
        borderRadius: t.radii.tileBr,
        boxShadow: t.shadowSoft,
      ),
      foregroundDecoration: _ring(t, t.radii.tileBr),
      child: AspectRatio(
        aspectRatio: large ? 16 / 9 : 4 / 3,
        child: Stack(
          fit: StackFit.expand,
          children: [
            _picture(compact: !large),
            if (showScrim)
              DecoratedBox(decoration: BoxDecoration(gradient: t.pictureScrim)),
            // One column: the corner's pill and badges on top, the name
            // under them in what's left, so at large text the name gives
            // up a line rather than running over the badges.
            Padding(
              padding: const EdgeInsets.all(CsSpace.s8),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if ((!online || camera.certificateChanged != null) && !large)
                    // "Certificate changed" wraps rather than running
                    // past the edge.
                    _StatusPill(label: _down(l) ?? l.camerasOffline),
                  if (overlays.badges &&
                      camera.activeKinds.isNotEmpty &&
                      online)
                    Wrap(
                      key: const Key('camera.badges'),
                      spacing: CsSpace.s4,
                      runSpacing: CsSpace.s4,
                      children: [
                        for (final k in camera.activeKinds)
                          CsActivityBadge(
                            key: ValueKey('badge.$k'),
                            kind: k,
                            label: kindLabel(l, k),
                            // Icons only at large text: labels would
                            // crowd the name out.
                            compact: !large || nameLines(context) == 2,
                          ),
                      ],
                    ),
                  if (overlays.name ||
                      (overlays.timestamp && at != null && online))
                    Expanded(
                      child: Padding(
                        padding: const EdgeInsetsDirectional.only(
                          start: CsSpace.s4,
                          end: CsSpace.s4,
                          top: CsSpace.s4,
                        ),
                        child: Align(
                          alignment: AlignmentDirectional.bottomStart,
                          child: _NameAndTime(
                            name: overlays.name ? camera.name : null,
                            time: overlays.timestamp && at != null && online
                                ? clockTime(
                                    at,
                                    Localizations.localeOf(context).toString(),
                                  )
                                : null,
                            large: large,
                            onPicture: showScrim,
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _row(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final last = camera.lastEventAt;
    final subtitle =
        _down(l) ??
        (last == null ? l.camerasQuiet : timeAgo(l, last, now, locale));
    return Container(
      padding: const EdgeInsets.all(CsSpace.s8),
      decoration: BoxDecoration(
        color: c.surfaceRaised,
        borderRadius: t.radii.cardBr,
        boxShadow: t.shadowSoft,
      ),
      foregroundDecoration: _ring(t, t.radii.cardBr),
      child: Row(
        children: [
          ClipRRect(
            borderRadius: t.radii.buttonBr,
            child: SizedBox(
              width: 112,
              height: 68,
              child: _picture(compact: true),
            ),
          ),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (overlays.name)
                  Text(
                    camera.name,
                    key: const Key('camera.name'),
                    style: t.text.tileTitle,
                    maxLines: nameLines(context),
                    overflow: TextOverflow.ellipsis,
                  ),
                if (overlays.timestamp || !camera.isOnline)
                  Text(subtitle, style: t.text.caption),
              ],
            ),
          ),
          if (overlays.badges && camera.isOnline)
            Wrap(
              spacing: CsSpace.s4,
              children: [
                for (final k in camera.activeKinds)
                  CsActivityBadge(
                    key: ValueKey('badge.$k'),
                    kind: k,
                    label: kindLabel(l, k),
                    compact: true,
                  ),
              ],
            ),
          const SizedBox(width: CsSpace.s4),
          Icon(CsIcons.caretRight, size: 18, color: c.inkMuted),
        ],
      ),
    );
  }
}

/// Placeholder tile while the list loads.
class CameraTileSkeleton extends StatelessWidget {
  const CameraTileSkeleton({required this.layout, super.key});
  final GridLayout layout;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    if (layout == GridLayout.list) {
      return CsSkeleton(height: 84, radius: t.radii.cardBr);
    }
    return AspectRatio(
      aspectRatio: layout == GridLayout.large ? 16 / 9 : 4 / 3,
      child: CsSkeleton(height: double.infinity, radius: t.radii.tileBr),
    );
  }
}

/// Name and picture time at the bottom of a tile: side by side on large
/// tiles, stacked on grid tiles (so a long name or large text still fits).
class _NameAndTime extends StatelessWidget {
  const _NameAndTime({
    required this.name,
    required this.time,
    required this.large,
    required this.onPicture,
  });

  final String? name;
  final String? time;
  final bool large;
  final bool onPicture;

  @override
  Widget build(BuildContext context) =>
      LayoutBuilder(builder: (context, box) => _build(context, box.maxHeight));

  /// The lines of [style] that fit in [height], at most [lines], at least
  /// one.
  static int _fit(
    BuildContext context,
    TextStyle style,
    double height,
    int lines,
  ) {
    if (!height.isFinite) return lines;
    final painter = TextPainter(
      text: TextSpan(text: 'Hg', style: style),
      textScaler: MediaQuery.textScalerOf(context),
      textDirection: Directionality.of(context),
    )..layout();
    final line = painter.height;
    painter.dispose();
    return (height / line).floor().clamp(1, lines);
  }

  Widget _build(BuildContext context, double height) {
    final t = context.cs;
    final c = t.colors;
    final nameStyle = (large ? t.text.headline : t.text.label).copyWith(
      color: onPicture ? c.onScrim : c.ink,
    );
    final timeStyle = t.text.caption.copyWith(
      color: c.onScrim.withValues(alpha: 0.85),
    );
    // Two lines at large text (finding 32), fewer when the badges above
    // leave less room.
    final lines = _fit(context, nameStyle, height, nameLines(context));
    final nameText = name == null
        ? null
        : Text(
            name!,
            key: const Key('camera.name'),
            maxLines: lines,
            overflow: TextOverflow.ellipsis,
            style: nameStyle,
          );
    final timeText = time == null
        ? null
        : Text(time!, maxLines: 1, style: timeStyle);
    if (large) {
      return Row(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          Expanded(child: nameText ?? const SizedBox.shrink()),
          if (timeText != null) ...[
            const SizedBox(width: CsSpace.s8),
            timeText,
          ],
        ],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      // At large text the name's second line takes the time's place: a
      // small tile has room for two lines, not three (finding 32). The
      // time also goes when the badges leave room for one line.
      children: [
        ?nameText,
        if (nameLines(context) == 1 && _fit(context, nameStyle, height, 2) == 2)
          ?timeText,
      ],
    );
  }
}

/// "Offline" on a small tile's corner.
class _StatusPill extends StatelessWidget {
  const _StatusPill({required this.label});
  final String label;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Container(
      padding: const EdgeInsets.symmetric(
        horizontal: CsSpace.s8,
        vertical: CsSpace.s2,
      ),
      decoration: BoxDecoration(
        color: t.colors.surfaceRaised,
        borderRadius: t.radii.pillBr,
      ),
      child: Text(
        label,
        maxLines: 2,
        overflow: TextOverflow.ellipsis,
        style: t.text.caption.copyWith(color: t.colors.ink),
      ),
    );
  }
}

/// A camera's name on its tile: two lines at large text, so "Living room"
/// isn't cut to "Living R…" (finding 32); one otherwise.
int nameLines(BuildContext context) =>
    MediaQuery.textScalerOf(context).scale(10) > 13 ? 2 : 1;
