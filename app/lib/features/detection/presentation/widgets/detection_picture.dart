import 'dart:typed_data';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';

/// The camera's latest picture at its own shape, with [overlay] drawn over
/// it (a zone, masks). Without a picture, a calm placeholder: the overlay
/// still lines up with where the picture would be.
class DetectionPicture extends StatelessWidget {
  const DetectionPicture({
    required this.picture,
    required this.aspect,
    required this.overlay,
    super.key,
  });

  final Uint8List? picture;

  /// Width over height.
  final double aspect;
  final Widget overlay;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final bytes = picture;
    return AspectRatio(
      aspectRatio: aspect,
      child: ClipRRect(
        borderRadius: t.radii.cardBr,
        child: Stack(
          fit: StackFit.expand,
          children: [
            if (bytes != null)
              Image.memory(bytes, fit: BoxFit.fill, gaplessPlayback: true)
            else
              ColoredBox(
                color: t.colors.surface,
                child: Center(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Icon(CsIcons.image, size: 28, color: t.colors.inkMuted),
                      const SizedBox(height: CsSpace.s6),
                      Text(
                        context.l10n.detectionNoPicture,
                        style: t.text.caption,
                      ),
                    ],
                  ),
                ),
              ),
            overlay,
          ],
        ),
      ),
    );
  }
}

/// A pan that claims the finger on touch-down, so dragging over a picture
/// in a scrolling page paints or moves instead of scrolling (the
/// joystick's trap, app/AGENTS.md).
class EagerPan extends PanGestureRecognizer {
  @override
  void addAllowedPointer(PointerDownEvent event) {
    super.addAllowedPointer(event);
    resolve(GestureDisposition.accepted);
  }

  @override
  String get debugDescription => 'eager pan';
}

/// Two buttons side by side, or one over the other when large text would
/// cut their labels.
class ButtonPair extends StatelessWidget {
  const ButtonPair({required this.first, required this.second, super.key});
  final Widget first;
  final Widget second;

  @override
  Widget build(BuildContext context) {
    final large = MediaQuery.textScalerOf(context).scale(16) / 16 > 1.4;
    if (large) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          first,
          const SizedBox(height: CsSpace.s12),
          second,
        ],
      );
    }
    return Row(
      children: [
        Expanded(child: first),
        const SizedBox(width: CsSpace.s12),
        Expanded(child: second),
      ],
    );
  }
}
