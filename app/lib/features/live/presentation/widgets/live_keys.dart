import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Live view's keyboard (ADR 0108; tablets have keyboards too):
/// - F: full screen, and back;
/// - Esc in full screen: back to the page;
/// - the arrow keys: a PTZ camera moves while one is held (two at once: a
///   diagonal) and stops when it's let go, as the joystick does.
///
/// It takes the keyboard's focus when it opens, so the keys work without a
/// click first. A focused button still gets Enter and Space.
class LiveKeys extends StatefulWidget {
  const LiveKeys({
    required this.onFullscreen,
    required this.child,
    this.fullscreen = false,
    super.key,
  });

  final VoidCallback onFullscreen;
  final bool fullscreen;
  final Widget child;

  @override
  State<LiveKeys> createState() => _LiveKeysState();
}

class _LiveKeysState extends State<LiveKeys> {
  final _focus = FocusNode(debugLabel: 'live keys');
  final _held = <LogicalKeyboardKey>{};

  static const LogicalKeyboardKey _left = LogicalKeyboardKey.arrowLeft;
  static const LogicalKeyboardKey _right = LogicalKeyboardKey.arrowRight;
  static const LogicalKeyboardKey _up = LogicalKeyboardKey.arrowUp;
  static const LogicalKeyboardKey _down = LogicalKeyboardKey.arrowDown;
  static final Set<LogicalKeyboardKey> _arrows = {_left, _right, _up, _down};

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _focus.requestFocus();
    });
  }

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  LiveCubit get _cubit => context.read<LiveCubit>();

  /// Whether the arrows move the camera: one that pans or tilts, online,
  /// for someone who controls it, with live view on.
  bool get _canMove {
    final cubit = _cubit;
    final camera = cubit.state.camera;
    return camera != null &&
        camera.isOnline &&
        camera.capabilities.canMove &&
        cubit.controls &&
        cubit.hub.permissionsOn(cubit.state.cameraId).live;
  }

  /// The direction the held arrows make, or null.
  PtzDirection? _direction() {
    final ptz = _cubit.state.camera?.capabilities.ptz;
    int axis(LogicalKeyboardKey minus, LogicalKeyboardKey plus) =>
        (_held.contains(plus) ? 1 : 0) - (_held.contains(minus) ? 1 : 0);
    final h = (ptz?.pan ?? false) ? axis(_left, _right) : 0;
    final v = (ptz?.tilt ?? false) ? axis(_up, _down) : 0;
    return switch ((h, v)) {
      (-1, 0) => PtzDirection.left,
      (1, 0) => PtzDirection.right,
      (0, -1) => PtzDirection.up,
      (0, 1) => PtzDirection.down,
      (-1, -1) => PtzDirection.leftUp,
      (-1, 1) => PtzDirection.leftDown,
      (1, -1) => PtzDirection.rightUp,
      (1, 1) => PtzDirection.rightDown,
      _ => null,
    };
  }

  void _move() {
    final d = _direction();
    if (d == null) {
      _cubit.ptzRelease();
    } else {
      _cubit.ptzPress(d);
    }
  }

  void _letGo() {
    if (_held.isEmpty) return;
    _held.clear();
    _cubit.ptzRelease();
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent e) {
    final key = e.logicalKey;
    if (_arrows.contains(key)) {
      if (!_canMove) {
        _letGo();
        return KeyEventResult.ignored;
      }
      switch (e) {
        case KeyDownEvent():
          _held.add(key);
        case KeyUpEvent():
          _held.remove(key);
        default:
          // Held: the cubit repeats the move on its own.
          return KeyEventResult.handled;
      }
      _move();
      return KeyEventResult.handled;
    }
    if (e is! KeyDownEvent) return KeyEventResult.ignored;
    final keys = HardwareKeyboard.instance;
    final plain =
        !keys.isControlPressed && !keys.isMetaPressed && !keys.isAltPressed;
    if (key == LogicalKeyboardKey.keyF && plain) {
      widget.onFullscreen();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.escape && widget.fullscreen) {
      widget.onFullscreen();
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) => Focus(
    focusNode: _focus,
    autofocus: true,
    onKeyEvent: _onKey,
    // Focus went elsewhere with an arrow held: its key-up won't come here.
    onFocusChange: (focused) {
      if (!focused) _letGo();
    },
    child: widget.child,
  );
}
