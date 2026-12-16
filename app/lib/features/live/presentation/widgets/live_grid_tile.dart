import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/features/live/domain/live_grid.dart';
import 'package:camstead/features/live/presentation/widgets/privacy_zones_overlay.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// What a tile says after the camera's name (semantics) and over its
/// picture when it can't play.
String tileStatusLabel(AppLocalizations l, LiveTile tile) =>
    switch (tile.status) {
      TileStatus.waiting || TileStatus.connecting => l.liveConnecting,
      TileStatus.live => l.liveGridLive,
      TileStatus.offline when tile.failure?.code == 'codec_unsupported' =>
        l.liveCodecGrid,
      TileStatus.offline => l.liveGridOffline,
      TileStatus.privacy => l.livePrivacyOn,
      TileStatus.notAllowed when tile.failure?.code == 'live_off' =>
        l.liveGridLiveOff,
      // Ring's video through Ring's cloud, off (ADR 0061).
      TileStatus.notAllowed when tile.failure?.code == 'cloud_video_off' =>
        l.cloudVideoOff(cloudMakerName(tile.camera.cloudMaker)),
      TileStatus.notAllowed => l.liveGridNotShared,
      TileStatus.noVideo => l.liveGridNoVideo,
      TileStatus.relayLimit => l.liveGridRelayLimit,
      TileStatus.held => l.liveGridHeld,
    };

/// One camera in the live grid: its picture under a shimmer until the
/// first frame, then the video; a calm line when it can't play.
class LiveGridTileView extends StatelessWidget {
  const LiveGridTileView({required this.tile, this.onTap, super.key});

  final LiveTile tile;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final status = tile.status;
    final live = status == TileStatus.live;
    final starting =
        status == TileStatus.waiting || status == TileStatus.connecting;
    final picture = tile.picture;
    // Offline, asleep or not allowed: the surface, no old picture.
    final bare =
        status == TileStatus.offline ||
        status == TileStatus.privacy ||
        status == TileStatus.notAllowed;
    final view = tile.view;
    return CsPressable(
      onTap: onTap,
      pressedScale: 0.97,
      semanticsLabel: '${tile.camera.name}, ${tileStatusLabel(l, tile)}',
      child: ExcludeSemantics(
        child: ClipRRect(
          borderRadius: t.radii.tileBr,
          child: ColoredBox(
            color: c.scrim,
            child: Stack(
              fit: StackFit.expand,
              children: [
                Hero(
                  tag: cameraHeroTag(tile.id),
                  child: picture == null || bare
                      ? ColoredBox(color: c.surface)
                      : Image.memory(
                          picture,
                          fit: BoxFit.cover,
                          gaplessPlayback: true,
                          excludeFromSemantics: true,
                          cacheWidth: 640,
                        ),
                ),
                // Connecting: the picture dims and a highlight sweeps.
                if (!bare)
                  AnimatedOpacity(
                    opacity: live ? 0 : 1,
                    duration: CsMotion.of(context, CsMotion.slow),
                    child: CsShimmer(
                      enabled: starting,
                      child: ColoredBox(
                        color: c.scrim.withValues(alpha: starting ? 0.35 : 0.6),
                      ),
                    ),
                  ),
                if (view != null)
                  AnimatedOpacity(
                    key: const Key('grid.video'),
                    opacity: live ? 1 : 0,
                    duration: CsMotion.of(context, CsMotion.slow),
                    curve: CsMotion.baseCurve,
                    child: view.buildView(context, fit: BoxFit.cover),
                  ),
                // The hub's privacy zones (ADR 0112) over its video.
                if (tile.camera.privacyZones.isNotEmpty)
                  PrivacyZonesOverlay(
                    areas: tile.camera.privacyZones,
                    aspect:
                        (tile.camera.stream('sub') ??
                                tile.camera.streams.firstOrNull)
                            ?.aspectRatio ??
                        16 / 9,
                  ),
                // Small tiles: large text grows up to 1.5×, so the state
                // and the name both fit (the semantics label has them all).
                MediaQuery.withClampedTextScaling(
                  maxScaleFactor: 1.5,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Expanded(
                        child: AnimatedSwitcher(
                          duration: CsMotion.of(context, CsMotion.base),
                          child: status.calm
                              ? _Calm(
                                  key: ValueKey(status),
                                  tile: tile,
                                  onSurface: bare,
                                )
                              : Align(
                                  alignment: AlignmentDirectional.topStart,
                                  child: Padding(
                                    padding: const EdgeInsets.all(CsSpace.s6),
                                    child: MediaQuery.withClampedTextScaling(
                                      maxScaleFactor: 1.2,
                                      child: CsLiveBadge(
                                        label: l.liveBadge,
                                        active: live,
                                      ),
                                    ),
                                  ),
                                ),
                        ),
                      ),
                      _Name(name: tile.camera.name, onPicture: !bare),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The camera's name along the bottom, on a scrim over a picture.
class _Name extends StatelessWidget {
  const _Name({required this.name, required this.onPicture});
  final String name;
  final bool onPicture;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    return DecoratedBox(
      decoration: BoxDecoration(gradient: onPicture ? t.pictureScrim : null),
      child: Padding(
        padding: EdgeInsetsDirectional.fromSTEB(
          CsSpace.s8,
          onPicture ? CsSpace.s12 : CsSpace.s2,
          CsSpace.s8,
          CsSpace.s6,
        ),
        child: Text(
          name,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: t.text.caption.copyWith(color: onPicture ? c.onScrim : c.ink),
        ),
      ),
    );
  }
}

/// An icon and a few words, in the middle of a tile that can't play.
class _Calm extends StatelessWidget {
  const _Calm({required this.tile, required this.onSurface, super.key});
  final LiveTile tile;
  final bool onSurface;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final icon = switch (tile.status) {
      TileStatus.offline => CsIconsFill.cameraSlash,
      TileStatus.privacy => CsIconsFill.eyeSlash,
      TileStatus.notAllowed when tile.failure?.code == 'cloud_video_off' =>
        CsIconsFill.cloudSlash,
      TileStatus.notAllowed => CsIconsFill.lockKey,
      TileStatus.relayLimit => CsIconsFill.hourglassMedium,
      TileStatus.held => CsIconsFill.pause,
      _ => CsIconsFill.videoCameraSlash,
    };
    // The ink, not the muted one: the pale surface washed it out.
    final fg = onSurface ? c.ink : c.onScrim;
    return Padding(
      padding: const EdgeInsets.fromLTRB(CsSpace.s4, CsSpace.s6, CsSpace.s4, 0),
      child: Center(
        child: FittedBox(
          fit: BoxFit.scaleDown,
          // On a picture the words sit on a soft scrim of their own, so a
          // bright photo (a window, a lamp) can't wash them out.
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: onSurface
                  ? null
                  : c.scrim.withValues(alpha: CsOpacity.dimmed),
              borderRadius: t.radii.buttonBr,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: CsSpace.s8,
                vertical: CsSpace.s4,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(icon, color: fg, size: 22),
                  const SizedBox(height: CsSpace.s4),
                  Text(
                    tileStatusLabel(l, tile),
                    key: Key('grid.state.${tile.id}'),
                    style: t.text.caption.copyWith(color: fg),
                    textAlign: TextAlign.center,
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
