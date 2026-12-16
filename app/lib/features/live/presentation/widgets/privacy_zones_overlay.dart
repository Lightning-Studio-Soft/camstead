import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:flutter/widgets.dart';

/// The hub's privacy zones (ADR 0112), drawn opaque over a camera's video:
/// `areas` are fractions of the video's own picture, which [fit] places in
/// this box at [aspect] (width over height), as the video under it is.
/// The video itself still holds them; this only covers them on screen.
class PrivacyZonesOverlay extends StatelessWidget {
  const PrivacyZonesOverlay({
    required this.areas,
    required this.aspect,
    this.fit = BoxFit.cover,
    super.key,
  });

  final List<MaskArea> areas;
  final double aspect;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) {
    if (areas.isEmpty) return const SizedBox.shrink();
    return IgnorePointer(
      child: ClipRect(
        child: CustomPaint(
          key: const Key('live.privacyZones'),
          size: Size.infinite,
          painter: _ZonesPainter(
            areas: areas,
            aspect: aspect,
            fit: fit,
            color: context.cs.colors.scrim.withValues(alpha: 1),
          ),
        ),
      ),
    );
  }
}

/// Where a picture of [aspect] sits in [box] with [fit], centred.
Rect videoRect(Size box, double aspect, BoxFit fit) {
  final a = aspect.isFinite && aspect > 0 ? aspect : 16 / 9;
  final fitted = applyBoxFit(fit, Size(a, 1), box).destination;
  return Alignment.center.inscribe(fitted, Offset.zero & box);
}

class _ZonesPainter extends CustomPainter {
  _ZonesPainter({
    required this.areas,
    required this.aspect,
    required this.fit,
    required this.color,
  });

  final List<MaskArea> areas;
  final double aspect;
  final BoxFit fit;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final v = videoRect(size, aspect, fit);
    final paint = Paint()..color = color;
    for (final a in areas) {
      // Rounded outwards, so no sliver of the area shows at its edges.
      canvas.drawRect(
        Rect.fromLTRB(
          (v.left + a.x * v.width).floorToDouble(),
          (v.top + a.y * v.height).floorToDouble(),
          (v.left + (a.x + a.width) * v.width).ceilToDouble(),
          (v.top + (a.y + a.height) * v.height).ceilToDouble(),
        ),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_ZonesPainter old) =>
      old.areas != areas ||
      old.aspect != aspect ||
      old.fit != fit ||
      old.color != color;
}
