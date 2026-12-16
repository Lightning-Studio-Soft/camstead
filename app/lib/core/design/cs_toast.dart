import 'dart:async';
import 'dart:collection';
import 'dart:math' as math;

import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:clock/clock.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';

enum CsToastKind { info, success, warning, error, reward }

/// One flash message (app/AGENTS.md → Design system).
@immutable
class CsToastMessage {
  CsToastMessage(
    this.text, {
    this.kind = CsToastKind.info,
    this.icon,
    this.actionLabel,
    this.onAction,
    this.actionKey,
    Duration? duration,
  }) : id = _nextId++,
       duration =
           duration ??
           defaultDuration(text, kind, hasAction: actionLabel != null);

  static int _nextId = 0;

  final int id;
  final String text;
  final CsToastKind kind;

  /// Overrides the kind's icon.
  final IconData? icon;

  /// A short button ("Undo", "Retry") on the toast; tapping it runs
  /// [onAction] and dismisses the toast.
  final String? actionLabel;
  final VoidCallback? onAction;
  final Key? actionKey;

  /// On screen before it leaves by itself (the clock stops while pressed).
  final Duration duration;

  /// Long enough to read: 2.5 s for a short line, more for long ones,
  /// errors and toasts with an action; at most 7 s.
  static Duration defaultDuration(
    String text,
    CsToastKind kind, {
    bool hasAction = false,
  }) {
    var ms = 2500 + math.max(0, text.length - 40) * 45;
    if (kind == CsToastKind.error) ms += 1500;
    if (hasAction) ms = math.max(ms, 5000);
    return Duration(milliseconds: ms.clamp(2500, 7000));
  }

  bool sameAs(CsToastMessage o) => o.text == text && o.kind == kind;
}

/// The toast queue: one on screen, the rest wait (errors first, at most
/// [maxWaiting]). The same message again while it's showing restarts its
/// clock and counts up ("×2") instead of queueing.
class CsToastController extends ChangeNotifier {
  /// The app's controller ([CsToastHost] in `App`); code without a
  /// `BuildContext` posts here with [CsToast.post].
  static final CsToastController global = CsToastController();

  static const maxWaiting = 3;

  final Queue<CsToastMessage> _waiting = Queue();
  CsToastMessage? _current;
  int _repeat = 1;
  int _restarts = 0;
  bool _leaving = false;

  CsToastMessage? get current => _current;
  bool get leaving => _leaving;

  /// How many times the [current] message was posted in a row.
  int get repeat => _repeat;

  /// Bumped when [current] is posted again (the host restarts its clock).
  int get restarts => _restarts;
  int get waiting => _waiting.length;
  bool get idle => _current == null && _waiting.isEmpty;

  void show(CsToastMessage message) {
    final now = _current;
    if (now != null && !_leaving && now.sameAs(message)) {
      _repeat++;
      _restarts++;
      notifyListeners();
      return;
    }
    if (_waiting.any(message.sameAs)) return;
    if (now == null) {
      _current = message;
      _repeat = 1;
    } else if (message.kind == CsToastKind.error) {
      // Errors wait in front of everything but older errors.
      final list = _waiting.toList();
      final at = list.indexWhere((m) => m.kind != CsToastKind.error);
      list.insert(at < 0 ? list.length : at, message);
      _waiting
        ..clear()
        ..addAll(list);
    } else {
      _waiting.add(message);
    }
    while (_waiting.length > maxWaiting) {
      final drop = _waiting.lastWhere(
        (m) => m.kind != CsToastKind.error,
        orElse: () => _waiting.last,
      );
      _waiting.remove(drop);
    }
    notifyListeners();
  }

  /// Starts the current toast's exit; the host calls [left] when it's gone.
  void dismiss() {
    if (_current == null || _leaving) return;
    _leaving = true;
    notifyListeners();
  }

  /// Clears the queue and the toast on screen (sign-out, tests).
  void clear() {
    _waiting.clear();
    if (_current != null) dismiss();
  }

  /// Empties everything at once, without an exit (a new app, tests).
  void reset() {
    _waiting.clear();
    _current = null;
    _leaving = false;
    _repeat = 1;
    notifyListeners();
  }

  /// The exit animation finished: the next one comes in.
  void left() {
    _leaving = false;
    _current = _waiting.isEmpty ? null : _waiting.removeFirst();
    _repeat = 1;
    notifyListeners();
  }
}

/// Shows flash messages: errors, confirmations, rewards. A small capsule
/// at the top, centered and sized to its text, so the back button and the
/// app bar's actions stay free; the rest of the screen keeps working while
/// it shows. It slides in, can be swiped up or tapped away, pauses while
/// held, and is announced to screen readers.
abstract final class CsToast {
  /// Shows [message] in the nearest [CsToastHost] (the app has one around
  /// every route, dialog and sheet); without one, in [context]'s overlay.
  static void show(
    BuildContext context,
    String message, {
    CsToastKind kind = CsToastKind.info,
    IconData? icon,
    String? actionLabel,
    VoidCallback? onAction,
    Key? actionKey,
    Duration? duration,
  }) => controllerOf(context).show(
    CsToastMessage(
      message,
      kind: kind,
      icon: icon,
      actionLabel: actionLabel,
      onAction: onAction,
      actionKey: actionKey,
      duration: duration,
    ),
  );

  /// For code without a `BuildContext` (repositories, services): shows
  /// in the app's host.
  static void post(CsToastMessage message) =>
      CsToastController.global.show(message);

  /// Dismisses the toast on screen near [context].
  static void dismiss(BuildContext context) => controllerOf(context).dismiss();

  static CsToastController controllerOf(BuildContext context) {
    final scope = context
        .getInheritedWidgetOfExactType<_CsToastScope>()
        ?.controller;
    if (scope != null) return scope;
    return _Fallback.controllerFor(context) ?? CsToastController.global;
  }
}

/// Puts the toasts above [child]: the app wraps its navigator in one
/// (`MaterialApp.builder`), so toasts show over every route and sheet.
class CsToastHost extends StatefulWidget {
  CsToastHost({required this.child, CsToastController? controller, super.key})
    : controller = controller ?? CsToastController.global;

  final Widget child;
  final CsToastController controller;

  /// Called as each toast appears (the app plays haptics here).
  static void Function(CsToastKind kind)? onShown;

  @override
  State<CsToastHost> createState() => _CsToastHostState();
}

class _CsToastHostState extends State<CsToastHost> {
  @override
  Widget build(BuildContext context) => _CsToastScope(
    controller: widget.controller,
    child: Stack(
      children: [
        widget.child,
        Positioned(
          top: 0,
          left: 0,
          right: 0,
          child: _ToastLayer(controller: widget.controller),
        ),
      ],
    ),
  );
}

class _CsToastScope extends InheritedWidget {
  const _CsToastScope({required this.controller, required super.child});
  final CsToastController controller;

  @override
  bool updateShouldNotify(_CsToastScope old) => old.controller != controller;
}

/// Without an [CsToastHost] (a widget test's app): one layer per overlay,
/// with its own queue.
abstract final class _Fallback {
  static final Expando<CsToastController> _byOverlay = Expando();

  static CsToastController? controllerFor(BuildContext context) {
    final overlay = Overlay.maybeOf(context, rootOverlay: true);
    if (overlay == null) return null;
    final existing = _byOverlay[overlay];
    if (existing != null) return existing;
    final controller = CsToastController();
    _byOverlay[overlay] = controller;
    overlay.insert(
      OverlayEntry(
        builder: (_) => Positioned(
          top: 0,
          left: 0,
          right: 0,
          child: _ToastLayer(controller: controller),
        ),
      ),
    );
    return controller;
  }
}

/// The toast on screen: enter, stay, leave; then the next one.
class _ToastLayer extends StatefulWidget {
  const _ToastLayer({required this.controller});
  final CsToastController controller;

  @override
  State<_ToastLayer> createState() => _ToastLayerState();
}

class _ToastLayerState extends State<_ToastLayer>
    with TickerProviderStateMixin {
  /// Shortest time a toast stays when others are waiting.
  static const minVisible = Duration(milliseconds: 1500);

  late final AnimationController _show = AnimationController(
    vsync: this,
    duration: CsMotion.slow,
    reverseDuration: CsMotion.base,
  );
  late final AnimationController _pulse = AnimationController(
    vsync: this,
    duration: CsMotion.base,
  );
  CsToastMessage? _shown;
  int _restarts = 0;
  Timer? _timer;
  DateTime _shownAt = clock.now();
  Duration _remaining = Duration.zero;
  DateTime? _resumedAt;
  double _drag = 0;
  double _height = 64;

  CsToastController get _c => widget.controller;

  @override
  void initState() {
    super.initState();
    _c.addListener(_sync);
    _show.addStatusListener(_onStatus);
    WidgetsBinding.instance.addPostFrameCallback((_) => _sync());
  }

  @override
  void didUpdateWidget(_ToastLayer old) {
    super.didUpdateWidget(old);
    if (old.controller != widget.controller) {
      old.controller.removeListener(_sync);
      _c.addListener(_sync);
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _c.removeListener(_sync);
    _show.dispose();
    _pulse.dispose();
    super.dispose();
  }

  bool get _reduced => MediaQuery.maybeDisableAnimationsOf(context) ?? false;

  void _sync() {
    if (!mounted) return;
    final current = _c.current;
    if (current == null) {
      if (_shown != null) setState(() => _shown = null);
      return;
    }
    if (_shown?.id != current.id) {
      _enter(current);
      return;
    }
    if (_c.leaving) {
      _leave();
      return;
    }
    if (_c.restarts != _restarts) {
      _restarts = _c.restarts;
      _start(current.duration);
      _pulse.forward(from: 0);
      setState(() {});
    }
    if (_c.waiting > 0) _yieldSoon();
  }

  void _enter(CsToastMessage m) {
    _timer?.cancel();
    setState(() {
      _shown = m;
      _restarts = _c.restarts;
      _drag = 0;
    });
    _shownAt = clock.now();
    _show
      ..duration = _reduced ? CsMotion.reduced : CsMotion.slow
      ..reverseDuration = _reduced ? CsMotion.reduced : CsMotion.base;
    _show.forward(from: 0);
    _start(m.duration);
    if (_c.waiting > 0) _yieldSoon();
    CsToastHost.onShown?.call(m.kind);
    final view = View.maybeOf(context);
    if (view != null) {
      unawaited(
        SemanticsService.sendAnnouncement(
          view,
          m.text,
          Directionality.of(context),
          assertiveness: m.kind == CsToastKind.error
              ? Assertiveness.assertive
              : Assertiveness.polite,
        ),
      );
    }
  }

  /// Others are waiting: leave once this one has been read a moment.
  void _yieldSoon() {
    final shownFor = clock.now().difference(_shownAt);
    final left = minVisible - shownFor;
    if (left <= Duration.zero) {
      _c.dismiss();
    } else if (_remaining > left) {
      _start(left);
    }
  }

  void _start(Duration d) {
    _timer?.cancel();
    _remaining = d;
    _resumedAt = clock.now();
    _timer = Timer(d, _c.dismiss);
  }

  void _pause() {
    final since = _resumedAt;
    if (_timer == null || since == null) return;
    _timer!.cancel();
    _timer = null;
    _remaining -= clock.now().difference(since);
    _resumedAt = null;
  }

  void _resume() {
    if (_timer != null || _shown == null || _c.leaving) return;
    _start(
      _remaining < const Duration(milliseconds: 800)
          ? const Duration(milliseconds: 800)
          : _remaining,
    );
  }

  void _leave() {
    _timer?.cancel();
    _timer = null;
    if (_show.status == AnimationStatus.dismissed) {
      _c.left();
    } else {
      _show.reverse();
    }
  }

  void _onStatus(AnimationStatus s) {
    if (s == AnimationStatus.dismissed && _c.leaving) _c.left();
  }

  void _onDragUpdate(DragUpdateDetails d) {
    _pause();
    setState(() {
      final next = _drag + d.delta.dy;
      // Up follows the finger; down resists.
      _drag = next > 0 ? next * 0.25 : next;
    });
  }

  void _onDragEnd(DragEndDetails d) {
    final v = d.primaryVelocity ?? 0;
    if (_drag < -_height * 0.35 || v < -350) {
      _c.dismiss();
    } else {
      setState(() => _drag = 0);
      _resume();
    }
  }

  @override
  Widget build(BuildContext context) {
    final m = _shown;
    if (m == null) return const SizedBox.shrink();
    final width = MediaQuery.sizeOf(context).width;
    // Leaves the back button and the app bar's actions free.
    final maxWidth = math.min<double>(
      420,
      math.max<double>(200, width - 2 * 56),
    );
    final reduced = _reduced;
    final enter = CurvedAnimation(
      parent: _show,
      curve: reduced ? Curves.linear : Curves.easeOutBack,
      reverseCurve: Curves.easeInCubic,
    );
    final fade = CurvedAnimation(
      parent: _show,
      curve: const Interval(0, 0.6, curve: Curves.easeOut),
      reverseCurve: Curves.easeIn,
    );
    final pulse = TweenSequence<double>([
      TweenSequenceItem(tween: Tween(begin: 1, end: 1.04), weight: 1),
      TweenSequenceItem(tween: Tween(begin: 1.04, end: 1), weight: 1),
    ]).animate(CurvedAnimation(parent: _pulse, curve: Curves.easeInOut));
    return SafeArea(
      bottom: false,
      child: Padding(
        padding: const EdgeInsets.only(top: CsSpace.s8),
        child: Align(
          alignment: Alignment.topCenter,
          child: ConstrainedBox(
            constraints: BoxConstraints(maxWidth: maxWidth),
            child: AnimatedBuilder(
              animation: Listenable.merge([_show, _pulse]),
              builder: (context, child) {
                final v = enter.value;
                final dy = reduced ? 0.0 : -(_height + CsSpace.s8) * (1 - v);
                final scale = (reduced ? 1.0 : 0.92 + 0.08 * v) * pulse.value;
                return Transform.translate(
                  offset: Offset(0, dy + _drag),
                  child: Transform.scale(
                    scale: scale,
                    alignment: Alignment.topCenter,
                    child: Opacity(
                      opacity: (fade.value * (1 + _drag / 120)).clamp(0, 1),
                      child: child,
                    ),
                  ),
                );
              },
              // Raw pointers pause the clock: a long press or a drag winning
              // the gesture arena can't resume it under the finger.
              child: Listener(
                onPointerDown: (_) => _pause(),
                onPointerUp: (_) => _resume(),
                onPointerCancel: (_) => _resume(),
                child: GestureDetector(
                  key: const Key('toast'),
                  behavior: HitTestBehavior.opaque,
                  onTap: _c.dismiss,
                  onVerticalDragUpdate: _onDragUpdate,
                  onVerticalDragEnd: _onDragEnd,
                  child: _Measured(
                    onHeight: (h) => _height = h,
                    child: CsToastView(
                      message: m,
                      repeat: _c.repeat,
                      onAction: m.onAction == null
                          ? null
                          : () {
                              m.onAction!();
                              _c.dismiss();
                            },
                      onDismiss: _c.dismiss,
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// One toast's capsule (the host animates it; the gallery and goldens show
/// it as is).
class CsToastView extends StatelessWidget {
  const CsToastView({
    required this.message,
    this.repeat = 1,
    this.onAction,
    this.onDismiss,
    super.key,
  });

  final CsToastMessage message;
  final int repeat;
  final VoidCallback? onAction;
  final VoidCallback? onDismiss;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final (icon, color) = switch (message.kind) {
      CsToastKind.info => (CsIconsFill.info, c.primary),
      CsToastKind.success => (CsIconsFill.checkCircle, c.success),
      CsToastKind.warning => (CsIconsFill.warning, c.warning),
      CsToastKind.error => (CsIconsFill.warningCircle, c.danger),
      CsToastKind.reward => (CsIconsFill.sparkle, c.primary),
    };
    // Up to 5 lines when the text is large, 3 otherwise.
    final big = MediaQuery.textScalerOf(context).scale(1) > 1.3;
    final line = <Widget>[
      Container(
        width: 32,
        height: 32,
        decoration: BoxDecoration(
          color: color.withValues(alpha: 0.14),
          shape: BoxShape.circle,
        ),
        child: Icon(message.icon ?? icon, color: color, size: 18),
      ),
      const SizedBox(width: CsSpace.s12),
      Flexible(
        child: Text(
          message.text,
          maxLines: big ? 5 : 3,
          overflow: TextOverflow.ellipsis,
          style: t.text.label,
        ),
      ),
      if (repeat > 1) ...[
        const SizedBox(width: CsSpace.s8),
        Text(
          '×$repeat',
          key: const Key('toast.repeat'),
          style: t.text.caption.copyWith(color: c.inkMuted),
        ),
      ],
    ];
    final action = onAction == null || message.actionLabel == null
        ? null
        : TextButton(
            key: message.actionKey ?? const Key('toast.action'),
            onPressed: onAction,
            style: TextButton.styleFrom(
              foregroundColor: c.primary,
              minimumSize: const Size(48, 40),
              padding: const EdgeInsets.symmetric(horizontal: CsSpace.s12),
              shape: const StadiumBorder(),
              textStyle: t.text.label,
            ),
            child: Text(message.actionLabel!),
          );
    return Semantics(
      container: true,
      liveRegion: true,
      label: message.text,
      onDismiss: onDismiss,
      excludeSemantics: onAction == null,
      child: Material(
        type: MaterialType.transparency,
        child: Container(
          key: ValueKey('toast.${message.kind.name}'),
          padding: const EdgeInsetsDirectional.fromSTEB(
            CsSpace.s8,
            CsSpace.s8,
            CsSpace.s16,
            CsSpace.s8,
          ),
          decoration: BoxDecoration(
            color: c.surfaceRaised,
            borderRadius: BorderRadius.circular(CsSpace.s24),
            border: Border.all(color: color.withValues(alpha: 0.28)),
            boxShadow: t.shadowFloat,
          ),
          child: big && action != null
              // Large text: the action goes under the words, so they
              // never break mid-word next to it.
              ? Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.end,
                  children: [
                    Row(mainAxisSize: MainAxisSize.min, children: line),
                    action,
                  ],
                )
              : Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    ...line,
                    if (action != null) ...[
                      const SizedBox(width: CsSpace.s8),
                      action,
                    ],
                  ],
                ),
        ),
      ),
    );
  }
}

/// Reports its child's height (how far a toast slides and swipes).
class _Measured extends SingleChildRenderObjectWidget {
  const _Measured({required this.onHeight, required super.child});
  final ValueChanged<double> onHeight;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderMeasured(onHeight);

  @override
  void updateRenderObject(BuildContext context, _RenderMeasured r) =>
      r.onHeight = onHeight;
}

class _RenderMeasured extends RenderProxyBox {
  _RenderMeasured(this.onHeight);
  ValueChanged<double> onHeight;

  @override
  void performLayout() {
    super.performLayout();
    onHeight(size.height);
  }
}
