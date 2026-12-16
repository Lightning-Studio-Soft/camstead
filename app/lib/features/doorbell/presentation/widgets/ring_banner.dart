import 'dart:math' as math;
import 'dart:typed_data';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// The ring sheet's card (ADR 0023): who rang, what the camera sees, and
/// Answer / Dismiss. The ring host slides it in; goldens draw it as is.
class RingBanner extends StatelessWidget {
  const RingBanner({
    required this.cameraName,
    required this.onAnswer,
    required this.onDismiss,
    this.picture,
    this.quiet = false,
    this.swing,
    super.key,
  });

  final String cameraName;
  final Uint8List? picture;

  /// In this phone's quiet hours: it says so (no sound, no buzz).
  final bool quiet;
  final VoidCallback onAnswer;
  final VoidCallback onDismiss;

  /// The bell's swing, -1…1 (null: still).
  final Animation<double>? swing;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final picture = this.picture;
    final bell = Icon(
      quiet ? CsIconsFill.bellSimpleZ : CsIconsFill.bellRinging,
      color: c.onPrimaryContainer,
      size: 20,
    );
    final swing = this.swing;
    final stacked = MediaQuery.textScalerOf(context).scale(1) > 1.3;
    final answerButton = CsButton(
      key: const Key('ring.answer'),
      label: l.doorbellAnswer,
      icon: CsIconsFill.phone,
      size: CsButtonSize.compact,
      onPressed: onAnswer,
    );
    final dismissButton = CsButton.secondary(
      key: const Key('ring.dismiss'),
      label: l.doorbellDismiss,
      icon: CsIconsBold.x,
      size: CsButtonSize.compact,
      onPressed: onDismiss,
    );
    // Above the navigator there's no Material: text styles and ink come
    // from this one (transparent, like a toast).
    return Semantics(
      container: true,
      liveRegion: true,
      label: '${l.doorbellTitle}, $cameraName',
      child: Material(
        type: MaterialType.transparency,
        child: Container(
          key: const Key('ring.sheet'),
          decoration: BoxDecoration(
            color: c.surfaceRaised,
            borderRadius: BorderRadius.circular(t.radii.sheet),
            boxShadow: t.shadowFloat,
            border: Border.all(color: c.line),
          ),
          padding: const EdgeInsets.all(CsSpace.card),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  ClipRRect(
                    borderRadius: t.radii.tileBr,
                    child: SizedBox(
                      width: 96,
                      height: 72,
                      child: picture == null
                          ? ColoredBox(
                              color: c.surface,
                              child: Icon(
                                CsIcons.doorOpen,
                                color: c.inkMuted,
                                size: 28,
                              ),
                            )
                          : Image.memory(
                              picture,
                              key: const Key('ring.picture'),
                              fit: BoxFit.cover,
                              gaplessPlayback: true,
                              excludeFromSemantics: true,
                            ),
                    ),
                  ),
                  const SizedBox(width: CsSpace.s12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            DecoratedBox(
                              decoration: BoxDecoration(
                                color: c.primaryContainer,
                                shape: BoxShape.circle,
                              ),
                              child: Padding(
                                padding: const EdgeInsets.all(CsSpace.s6),
                                child: swing == null
                                    ? bell
                                    : AnimatedBuilder(
                                        animation: swing,
                                        builder: (context, child) =>
                                            Transform.rotate(
                                              angle: swing.value * math.pi / 9,
                                              alignment: Alignment.topCenter,
                                              child: child,
                                            ),
                                        child: bell,
                                      ),
                              ),
                            ),
                            const SizedBox(width: CsSpace.s8),
                            Expanded(
                              child: Text(
                                cameraName,
                                key: const Key('ring.camera'),
                                style: t.text.label.copyWith(color: c.inkMuted),
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: CsSpace.s6),
                        Text(
                          l.doorbellTitle,
                          style: t.text.headline,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                        ),
                        if (quiet) ...[
                          const SizedBox(height: CsSpace.s2),
                          Text(
                            l.doorbellQuiet,
                            key: const Key('ring.quiet'),
                            style: t.text.caption,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
              ),
              const SizedBox(height: CsSpace.s16),
              // Side by side; stacked (Answer first) when large text would
              // cut their words.
              if (stacked) ...[
                answerButton,
                const SizedBox(height: CsSpace.s8),
                dismissButton,
              ] else
                Row(
                  children: [
                    Expanded(child: dismissButton),
                    const SizedBox(width: CsSpace.s12),
                    Expanded(child: answerButton),
                  ],
                ),
            ],
          ),
        ),
      ),
    );
  }
}
