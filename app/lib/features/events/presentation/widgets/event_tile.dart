import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/widgets/event_picture.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// One event in a timeline: picture, kind, camera and time. [compact]: a
/// smaller, flat row (History shows events without video this way, so the
/// clip cards lead).
class EventTile extends StatelessWidget {
  const EventTile({
    required this.hub,
    required this.event,
    required this.cameraName,
    required this.onTap,
    this.compact = false,
    this.selected = false,
    this.caption,
    super.key,
  });

  /// Cloud AI's line for this event (ADR 0116): shown instead of the hub's
  /// own caption (`event.ai.caption`, ADR 0113) when both exist.
  final String? caption;

  final HubRepository hub;
  final HubEvent event;
  final String? cameraName;
  final VoidCallback onTap;
  final bool compact;

  /// Open beside the list (two panes, ADR 0108): ringed in the primary.
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    // "Someone at Front Door" (2026-12-04).
    final kind = eventSentence(l, event, cameraName);
    // One line: Cloud AI's, else the hub's own (contracts/ai.md).
    final caption = pickCaption(
      cloud: switch (this.caption) {
        final text? => EventCaption(text: text, source: CaptionSource.cloud),
        null => null,
      },
      hub: switch (event.ai?.caption) {
        final text? => EventCaption(text: text, source: CaptionSource.hub),
        null => null,
      },
    );
    final time = clockTime(event.startedAt, locale);
    return CsPressable(
      key: Key('event.${event.id}'),
      onTap: onTap,
      pressedScale: 0.98,
      semanticsLabel: [kind, ?caption, time].join(', '),
      child: ExcludeSemantics(
        child: Container(
          padding: EdgeInsets.all(compact ? CsSpace.s6 : CsSpace.s8),
          decoration: BoxDecoration(
            color: compact ? c.surface : c.surfaceRaised,
            borderRadius: t.radii.cardBr,
            boxShadow: compact ? null : t.shadowSoft,
            border: t.isDark && !compact
                ? Border.all(color: c.line.withValues(alpha: 0.7))
                : null,
          ),
          foregroundDecoration: selected
              ? BoxDecoration(
                  borderRadius: t.radii.cardBr,
                  border: Border.all(color: c.primary, width: 3),
                )
              : null,
          child: Row(
            children: [
              ClipRRect(
                borderRadius: t.radii.buttonBr,
                child: SizedBox(
                  width: compact ? 72 : 104,
                  height: compact ? 44 : 64,
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      Hero(
                        tag: eventHeroTag(event.id),
                        child: EventPicture(hub: hub, event: event),
                      ),
                      if (event.hasClip)
                        const PositionedDirectional(
                          end: CsSpace.s4,
                          bottom: CsSpace.s4,
                          child: CsClipBadge(),
                        ),
                    ],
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
                        Container(
                          width: 8,
                          height: 8,
                          decoration: BoxDecoration(
                            color: t.badgeColor(event.kind),
                            shape: BoxShape.circle,
                          ),
                        ),
                        const SizedBox(width: CsSpace.s6),
                        Flexible(
                          child: Text(
                            kind,
                            key: Key('event.${event.id}.title'),
                            style: t.text.itemTitle,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                      ],
                    ),
                    // What happened, in a line (ADR 0113, ADR 0116).
                    if (caption != null) ...[
                      const SizedBox(height: CsSpace.s2),
                      Text(
                        caption,
                        key: Key('event.${event.id}.caption'),
                        style: t.text.caption.copyWith(color: c.ink),
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ],
                    const SizedBox(height: CsSpace.s2),
                    // "Now" by the time, leaving the sentence its width
                    // (2026-12-04).
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            time,
                            key: Key('event.${event.id}.time'),
                            style: t.text.caption,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                        if (event.ongoing) ...[
                          const SizedBox(width: CsSpace.s8),
                          Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: CsSpace.s8,
                              vertical: CsSpace.s2,
                            ),
                            decoration: BoxDecoration(
                              color: c.live.withValues(alpha: 0.12),
                              borderRadius: t.radii.pillBr,
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Container(
                                  width: 6,
                                  height: 6,
                                  decoration: BoxDecoration(
                                    color: c.live,
                                    shape: BoxShape.circle,
                                  ),
                                ),
                                const SizedBox(width: CsSpace.s4),
                                Text(
                                  l.timeOngoing,
                                  style: t.text.caption.copyWith(color: c.ink),
                                ),
                              ],
                            ),
                          ),
                        ],
                      ],
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// A new event's arrival: it opens room at the top, then slides down into
/// it. Reduce motion: a fade.
class GrowIn extends StatefulWidget {
  const GrowIn({required this.child, this.onDone, super.key});
  final Widget child;
  final VoidCallback? onDone;

  @override
  State<GrowIn> createState() => _GrowInState();
}

class _GrowInState extends State<GrowIn> with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(vsync: this);
  var _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    _c.duration = CsMotion.reduce(context)
        ? CsMotion.reduced
        : CsSprings.settle.duration + CsMotion.fast;
    unawaited(
      _c.forward().whenComplete(() {
        if (mounted) widget.onDone?.call();
      }),
    );
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (CsMotion.reduce(context)) {
      return FadeTransition(opacity: _c, child: widget.child);
    }
    final size = CurvedAnimation(
      parent: _c,
      curve: const Interval(0, 0.45, curve: Curves.easeOutCubic),
    );
    final slide = Tween<Offset>(begin: const Offset(0, -0.6), end: Offset.zero)
        .animate(
          CurvedAnimation(
            parent: _c,
            curve: Interval(0.1, 1, curve: CsSprings.settle),
          ),
        );
    final fade = CurvedAnimation(
      parent: _c,
      curve: const Interval(0.1, 0.5, curve: Curves.easeOut),
    );
    return SizeTransition(
      sizeFactor: size,
      alignment: Alignment.bottomCenter,
      child: FadeTransition(
        opacity: fade,
        child: SlideTransition(position: slide, child: widget.child),
      ),
    );
  }
}

/// An item deleted (here or on another phone) leaving the list: it shrinks
/// and fades while the rest close the gap, then [onDone] removes it. Reduce
/// motion: a fade, then gone.
class FoldAway extends StatefulWidget {
  const FoldAway({required this.child, required this.onDone, super.key});
  final Widget child;
  final VoidCallback onDone;

  @override
  State<FoldAway> createState() => _FoldAwayState();
}

class _FoldAwayState extends State<FoldAway>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(vsync: this);
  var _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    _c.duration = CsMotion.reduce(context) ? CsMotion.reduced : CsMotion.slow;
    unawaited(
      _c.forward().whenComplete(() {
        if (mounted) widget.onDone();
      }),
    );
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final gone = ReverseAnimation(_c);
    if (CsMotion.reduce(context)) {
      return FadeTransition(opacity: gone, child: widget.child);
    }
    final fade = CurvedAnimation(
      parent: gone,
      curve: const Interval(0.5, 1, curve: Curves.easeOut),
    );
    final size = CurvedAnimation(
      parent: gone,
      curve: const Interval(0, 0.7, curve: Curves.easeInOutCubic),
    );
    final scale = Tween<double>(begin: 0.92, end: 1).animate(fade);
    return IgnorePointer(
      child: SizeTransition(
        sizeFactor: size,
        alignment: Alignment.topCenter,
        child: FadeTransition(
          opacity: fade,
          child: ScaleTransition(scale: scale, child: widget.child),
        ),
      ),
    );
  }
}
