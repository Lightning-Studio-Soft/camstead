import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// An event's snapshot: a shimmer (with a spinner on the event's own page,
/// [waiting]), then the picture fading in. Events
/// without a snapshot show the kind's icon on a tinted ground.
class EventPicture extends StatefulWidget {
  const EventPicture({
    required this.hub,
    required this.event,
    this.initial,
    this.waiting,
    this.preview = false,
    super.key,
  });

  final HubRepository hub;
  final HubEvent event;
  final Uint8List? initial;

  /// Whether a picture is on its way, when the page knows better than the
  /// widget (the alert's own picture comes from elsewhere): a spinner shows
  /// while it is. Null: while this widget fetches the snapshot.
  final bool? waiting;

  /// [initial] is the alert's own picture, not the hub's snapshot: the
  /// hub's snapshot, once this widget has it, is never replaced by it.
  final bool preview;

  @override
  State<EventPicture> createState() => _EventPictureState();
}

class _EventPictureState extends State<EventPicture> {
  Uint8List? _bytes;

  /// [_bytes] is the hub's snapshot.
  var _hubs = false;
  var _done = false;

  EventThumbs get _thumbs => GetIt.I<EventThumbs>();

  @override
  void initState() {
    super.initState();
    _start();
  }

  /// An event that just started gets its picture a moment later.
  @override
  void didUpdateWidget(EventPicture old) {
    super.didUpdateWidget(old);
    final other = old.event.id != widget.event.id;
    final next = widget.initial;
    if (other) {
      _start();
    } else if (next != null && !identical(next, _bytes)) {
      // The hub's snapshot over the alert's picture: the same widget under
      // the same key, so nothing flashes.
      if (!(widget.preview && _hubs)) {
        _bytes = next;
        _hubs = !widget.preview;
      }
      _done = true;
    } else if (_bytes == null &&
        widget.event.hasSnapshot &&
        !old.event.hasSnapshot) {
      _start();
    }
  }

  void _start() {
    final kept = _thumbs.peek(widget.hub.hubId, widget.event.id);
    _hubs = kept != null || (widget.initial != null && !widget.preview);
    _bytes = kept ?? widget.initial;
    _done = _bytes != null || !widget.event.hasSnapshot;
    if (!_done) unawaited(_load());
  }

  Future<void> _load() async {
    final id = widget.event.id;
    final b = await _thumbs.load(widget.hub, id);
    if (!mounted || id != widget.event.id) return;
    setState(() {
      // A null answer doesn't take away what the alert brought.
      _bytes = b ?? _bytes;
      if (b != null) _hubs = true;
      _done = true;
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final b = _bytes;
    final Widget child;
    if (b != null) {
      child = Image.memory(
        b,
        key: const ValueKey('img'),
        fit: BoxFit.cover,
        gaplessPlayback: true,
        excludeFromSemantics: true,
        cacheWidth: 640,
      );
    } else if (widget.waiting ?? !_done) {
      child = Stack(
        key: const ValueKey('loading'),
        fit: StackFit.expand,
        children: [
          CsShimmer(child: ColoredBox(color: t.colors.surface)),
          // The event's page says it plainly; a list's tiles stay a shimmer.
          if (widget.waiting != null)
            Center(
              child: CsSpinner(
                key: const Key('event.pictureSpinner'),
                size: CsSpace.s32,
                label: context.l10n.commonLoading,
              ),
            ),
        ],
      );
    } else {
      final color = t.badgeColor(widget.event.kind);
      child = ColoredBox(
        key: const ValueKey('none'),
        color: color.withValues(alpha: 0.14),
        child: Center(
          child: Icon(detectionIcon(widget.event.kind), color: color, size: 28),
        ),
      );
    }
    return AnimatedSwitcher(
      duration: CsMotion.of(context, CsMotion.base),
      layoutBuilder: (current, previous) =>
          Stack(fit: StackFit.expand, children: [...previous, ?current]),
      child: child,
    );
  }
}
