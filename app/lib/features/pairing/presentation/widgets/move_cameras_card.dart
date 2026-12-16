import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/pairing/data/move_to_hub.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// A phone set up with "Phone only" and paired with a hub it owns: move
/// its cameras to that hub, the active one (ADR 0018). Right after pairing
/// (the pair screen), or later from the hub's settings. Nothing shows
/// otherwise. After a move, the cameras that stayed show with the reason
/// and Try again.
class MoveCamerasCard extends StatefulWidget {
  const MoveCamerasCard({
    required this.hubName,
    this.onOffer,
    this.onDone,
    super.key,
  });
  final String hubName;

  /// The offer shows (true) or went away (false).
  final ValueChanged<bool>? onOffer;

  /// Every camera moved, or Not now: nothing more to show.
  final VoidCallback? onDone;

  @override
  State<MoveCamerasCard> createState() => _MoveCamerasCardState();
}

class _MoveCamerasCardState extends State<MoveCamerasCard> {
  late final MoveToHub _move = MoveToHub(
    phoneHub: GetIt.I<PhoneHub>(),
    sessions: GetIt.I<HubSessions>(),
  );
  int _count = 0;
  bool _moving = false;
  bool _done = false;

  /// After a move: the cameras that stayed on this phone, and why.
  List<MoveFailure> _stayed = const [];

  @override
  void initState() {
    super.initState();
    // Only phones set up with "Phone only" have cameras to move.
    if (GetIt.I<PhoneHub>().hubId == null) return;
    unawaited(() async {
      final n = await _move.camerasToMove();
      if (!mounted) return;
      setState(() => _count = n);
      widget.onOffer?.call(n > 0);
    }());
  }

  Future<void> _run() async {
    final l = context.l10n;
    setState(() => _moving = true);
    final r = await _move.move();
    if (!mounted) return;
    setState(() {
      _moving = false;
      _done = r.complete;
      _stayed = r.failed;
    });
    // Whatever stayed, opening the cameras is the next step.
    widget.onOffer?.call(false);
    if (r.moved > 0) {
      CsToast.show(context, l.pairingMoved(r.moved), kind: CsToastKind.success);
    }
    if (r.complete) widget.onDone?.call();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    if (_count == 0 || _done) return const SizedBox.shrink();
    final stayed = _stayed.isNotEmpty;
    return Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s20),
      child: CsCard(
        key: Key(stayed ? 'pair.moveStayed' : 'pair.move'),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              stayed ? l.pairingMoveStayed(_stayed.length) : l.pairingMoveTitle,
              style: t.text.headline,
            ),
            const SizedBox(height: CsSpace.s4),
            Text(
              stayed
                  ? l.pairingMoveStayedHelper(_stayed.length)
                  : PlatformCaps.current.desktop
                  ? l.desktopPairingMoveHelper(_count, widget.hubName)
                  : l.pairingMoveHelper(_count, widget.hubName),
              style: t.text.body.copyWith(color: t.colors.inkMuted),
            ),
            const SizedBox(height: CsSpace.s16),
            // Each camera that stayed, with the hub's reason.
            for (final f in _stayed)
              CsRow(
                key: Key('pair.stayed.${f.name}'),
                icon: CsIconsFill.videoCamera,
                title: f.name,
                subtitle: failureText(l, f.failure),
                showChevron: false,
              ),
            if (stayed) ...[
              const SizedBox(height: CsSpace.s16),
              CsButton.secondary(
                key: const Key('pair.moveRetry'),
                label: l.pairingMoveRetry,
                loading: _moving,
                onPressed: _moving ? null : () => unawaited(_run()),
              ),
            ] else ...[
              CsButton(
                key: const Key('pair.moveGo'),
                label: l.pairingMove,
                loading: _moving,
                onPressed: _moving ? null : () => unawaited(_run()),
              ),
              const SizedBox(height: CsSpace.s4),
              CsButton.ghost(
                key: const Key('pair.moveLater'),
                label: l.pairingMoveLater,
                expand: true,
                size: CsButtonSize.large,
                onPressed: _moving
                    ? null
                    : () {
                        setState(() => _count = 0);
                        widget.onOffer?.call(false);
                        widget.onDone?.call();
                      },
              ),
            ],
          ],
        ),
      ),
    );
  }
}
