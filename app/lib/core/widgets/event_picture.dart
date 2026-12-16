import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// An event's snapshot: a shimmer, then the picture fading in. Events
/// without a snapshot show the kind's icon on a tinted ground.
class EventPicture extends StatefulWidget {
  const EventPicture({
    required this.hub,
    required this.event,
    this.initial,
    super.key,
  });

  final HubRepository hub;
  final HubEvent event;
  final Uint8List? initial;

  @override
  State<EventPicture> createState() => _EventPictureState();
}

class _EventPictureState extends State<EventPicture> {
  Uint8List? _bytes;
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
    final came =
        _bytes == null &&
        (widget.initial != null ||
            (widget.event.hasSnapshot && !old.event.hasSnapshot));
    if (other || came) _start();
  }

  void _start() {
    _bytes = widget.initial ?? _thumbs.peek(widget.hub.hubId, widget.event.id);
    _done = _bytes != null || !widget.event.hasSnapshot;
    if (!_done) unawaited(_load());
  }

  Future<void> _load() async {
    final id = widget.event.id;
    final b = await _thumbs.load(widget.hub, id);
    if (!mounted || id != widget.event.id) return;
    setState(() {
      _bytes = b;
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
    } else if (_done) {
      final color = t.badgeColor(widget.event.kind);
      child = ColoredBox(
        key: const ValueKey('none'),
        color: color.withValues(alpha: 0.14),
        child: Center(
          child: Icon(detectionIcon(widget.event.kind), color: color, size: 28),
        ),
      );
    } else {
      child = CsShimmer(
        key: const ValueKey('loading'),
        child: ColoredBox(color: t.colors.surface),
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
