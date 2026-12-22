import 'dart:async';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/live/presentation/widgets/privacy_zones_overlay.dart';
import 'package:camstead/features/live/presentation/widgets/zoomable_video.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:video_player/video_player.dart';

/// A clip over the whole screen, as live view's full screen: the video
/// alone, pinch to zoom, double-tap (or F, Esc, Back) to leave. A tap shows
/// the scrubber with play and the speed, or hides them; they go by
/// themselves while it plays. The same player as the page under it.
class ClipFullscreen extends StatefulWidget {
  const ClipFullscreen({
    required this.video,
    required this.transport,
    required this.bindings,
    this.privacyZones = const [],
    super.key,
  });

  final VideoPlayerController video;

  /// The page's own transport, drawn for over the video.
  final WidgetBuilder transport;

  /// The page's own keys (Space, ← and →).
  final Map<ShortcutActivator, VoidCallback> bindings;
  final List<MaskArea> privacyZones;

  @override
  State<ClipFullscreen> createState() => _ClipFullscreenState();
}

class _ClipFullscreenState extends State<ClipFullscreen> {
  static const _linger = Duration(seconds: 3);

  Timer? _hide;
  var _shown = true;
  late bool _playing = widget.video.value.isPlaying;

  @override
  void initState() {
    super.initState();
    widget.video.addListener(_follow);
    _later();
  }

  @override
  void dispose() {
    _hide?.cancel();
    widget.video.removeListener(_follow);
    super.dispose();
  }

  /// Paused, or at its end: the controls are there, and stay.
  void _follow() {
    final playing = widget.video.value.isPlaying;
    if (playing == _playing) return;
    _playing = playing;
    playing ? _later() : _show();
  }

  void _later() {
    _hide?.cancel();
    _hide = Timer(_linger, () {
      if (!mounted || !_playing || !_shown) return;
      // A screen reader can't tap to bring them back.
      if (MediaQuery.accessibleNavigationOf(context)) return;
      setState(() => _shown = false);
    });
  }

  void _show() {
    _later();
    if (!_shown) setState(() => _shown = true);
  }

  void _tap() {
    if (!_shown) return _show();
    _hide?.cancel();
    setState(() => _shown = false);
  }

  void _close() => Navigator.of(context).pop();

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    final l = context.l10n;
    final aspect = widget.video.value.aspectRatio;
    // Clear of the camera, the cut-out, the home indicator and a case over
    // the edge; the video runs under them.
    final safe = MediaQuery.viewPaddingOf(context);
    final sides = EdgeInsets.only(
      left: SideStripScope.leftMargin(context, CsSpace.s12) + safe.left,
      right: CsSpace.s12 + safe.right,
    );
    return CsPageKeys(
      bindings: {
        ...widget.bindings,
        const SingleActivator(LogicalKeyboardKey.keyF): _close,
        const SingleActivator(LogicalKeyboardKey.escape): _close,
      },
      child: SideStripImmersive(
        child: Scaffold(
          key: const Key('clip.full'),
          backgroundColor: c.scrim,
          body: MouseRegion(
            onHover: (_) => _show(),
            child: Stack(
              fit: StackFit.expand,
              children: [
                GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: _tap,
                  child: ZoomableVideo(
                    onDoubleTap: _close,
                    child: Center(
                      child: AspectRatio(
                        aspectRatio: aspect,
                        child: Stack(
                          fit: StackFit.expand,
                          children: [
                            VideoPlayer(widget.video),
                            if (widget.privacyZones.isNotEmpty)
                              PrivacyZonesOverlay(
                                areas: widget.privacyZones,
                                aspect: aspect,
                              ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
                IgnorePointer(
                  ignoring: !_shown,
                  child: ExcludeSemantics(
                    excluding: !_shown,
                    child: AnimatedOpacity(
                      key: const Key('clip.fullControls'),
                      opacity: _shown ? 1 : 0,
                      duration: CsMotion.of(context, CsMotion.base),
                      curve: CsMotion.baseCurve,
                      child: Stack(
                        children: [
                          PositionedDirectional(
                            top: 0,
                            start: 0,
                            child: Padding(
                              padding: EdgeInsets.fromLTRB(
                                sides.left,
                                CsSpace.s12 + safe.top,
                                sides.right,
                                0,
                              ),
                              child: CsCircleButton(
                                key: const Key('clip.exitFullscreen'),
                                icon: CsIconsBold.x,
                                variant: CsCircleVariant.scrim,
                                size: CsSpace.s40,
                                semanticsLabel: l.liveExitFullscreen,
                                onPressed: _close,
                              ),
                            ),
                          ),
                          Positioned(
                            left: 0,
                            right: 0,
                            bottom: 0,
                            child: DecoratedBox(
                              decoration: BoxDecoration(
                                gradient: LinearGradient(
                                  begin: Alignment.topCenter,
                                  end: Alignment.bottomCenter,
                                  colors: [
                                    c.scrim.withValues(alpha: 0),
                                    c.scrim.withValues(alpha: 0.75),
                                  ],
                                ),
                              ),
                              child: Padding(
                                padding: EdgeInsets.fromLTRB(
                                  sides.left,
                                  CsSpace.s32,
                                  sides.right,
                                  CsSpace.s8 + safe.bottom,
                                ),
                                // A finger on them keeps them there.
                                child: Listener(
                                  onPointerDown: (_) => _later(),
                                  onPointerMove: (_) => _later(),
                                  child: widget.transport(context),
                                ),
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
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
