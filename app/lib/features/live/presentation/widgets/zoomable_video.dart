import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Live video's picture with the gestures people expect from a camera app
/// (2026-12-04): pinch to zoom in up to [maxScale],
/// drag to look around once zoomed, double-tap for full screen (and back).
///
/// Not zoomed, a one-finger drag stays the page's: the page scrolls under
/// it. A double tap also zooms back out.
class ZoomableVideo extends StatefulWidget {
  const ZoomableVideo({
    required this.child,
    required this.onDoubleTap,
    this.maxScale = 4,
    super.key,
  });

  final Widget child;
  final VoidCallback onDoubleTap;
  final double maxScale;

  @override
  State<ZoomableVideo> createState() => _ZoomableVideoState();
}

class _ZoomableVideoState extends State<ZoomableVideo>
    with SingleTickerProviderStateMixin {
  final _transform = TransformationController();
  late final AnimationController _reset = AnimationController(vsync: this)
    ..addListener(_onReset);
  Animation<Matrix4>? _back;
  var _zoomed = false;

  @override
  void dispose() {
    _reset.dispose();
    _transform.dispose();
    super.dispose();
  }

  void _onReset() {
    if (_back case final a?) _transform.value = a.value;
  }

  void _onInteractionEnd(ScaleEndDetails _) {
    final zoomed = _transform.value.getMaxScaleOnAxis() > 1.01;
    if (zoomed != _zoomed) setState(() => _zoomed = zoomed);
  }

  /// Back to the whole picture, then the double tap's action.
  void _onDoubleTap() {
    if (_zoomed) {
      _reset.duration = CsMotion.of(context, CsMotion.base);
      _back = Matrix4Tween(
        begin: _transform.value,
        end: Matrix4.identity(),
      ).animate(CurvedAnimation(parent: _reset, curve: CsMotion.baseCurve));
      _reset.forward(from: 0);
      setState(() => _zoomed = false);
    }
    widget.onDoubleTap();
  }

  @override
  Widget build(BuildContext context) => GestureDetector(
    key: const Key('live.zoom'),
    onDoubleTap: _onDoubleTap,
    child: InteractiveViewer(
      transformationController: _transform,
      maxScale: widget.maxScale,
      // A one-finger drag pans only once zoomed in.
      panEnabled: _zoomed,
      onInteractionEnd: _onInteractionEnd,
      child: SizedBox.expand(child: widget.child),
    ),
  );
}
