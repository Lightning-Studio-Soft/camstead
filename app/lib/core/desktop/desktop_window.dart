import 'dart:async';
import 'dart:ui';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:window_manager/window_manager.dart';

/// Where the window was left: its place and size, and whether it filled
/// the screen (ADR 0109).
class WindowPlace {
  const WindowPlace(this.bounds, {this.maximized = false});

  final Rect bounds;
  final bool maximized;

  /// `x,y,width,height[,max]`; null for anything else or too small.
  static WindowPlace? parse(String? raw) {
    if (raw == null) return null;
    final parts = raw.split(',');
    if (parts.length < 4) return null;
    final n = parts.take(4).map(double.tryParse).nonNulls.toList();
    if (n.length < 4 || n.any((v) => !v.isFinite)) return null;
    final [x, y, w, h] = n;
    if (w < DesktopWindow.minimum.width || h < DesktopWindow.minimum.height) {
      return null;
    }
    return WindowPlace(
      Rect.fromLTWH(x, y, w, h),
      maximized: parts.length > 4 && parts[4] == 'max',
    );
  }

  String format() {
    String v(double d) => d.round().toString();
    final b = bounds;
    return [
      v(b.left),
      v(b.top),
      v(b.width),
      v(b.height),
      if (maximized) 'max',
    ].join(',');
  }
}

/// The window on Windows and Linux (window_manager): 1280 by 800 the first
/// time, centred, never under 400 by 600, then where the person left it.
/// macOS keeps its own (`MainFlutterWindow.swift`, the window's autosave).
class DesktopWindow with WindowListener {
  DesktopWindow._(this._prefs);

  static const minimum = Size(400, 600);
  static const first = Size(1280, 800);
  static const prefsKey = 'window.place';

  /// How long the window rests before its place is saved.
  static const settle = Duration(milliseconds: 600);

  final LocalPrefs _prefs;
  Timer? _save;

  /// Sets the window up before the first frame: nothing on macOS, phones
  /// or host tests. [hidden]: started at login as the hub (ADR 0109), so
  /// it isn't maximised now, which would show it.
  static Future<DesktopWindow?> setUp(
    LocalPrefs prefs, {
    bool hidden = false,
  }) async {
    final caps = PlatformCaps.current;
    if (!caps.windowManager || caps.isMacOS) return null;
    try {
      await windowManager.ensureInitialized();
      final place = WindowPlace.parse(prefs.getString(prefsKey));
      final options = WindowOptions(
        title: 'Camstead',
        minimumSize: minimum,
        size: place?.bounds.size ?? first,
        center: place == null,
      );
      final window = DesktopWindow._(prefs);
      await windowManager.waitUntilReadyToShow(options, () async {
        if (place != null) {
          await windowManager.setBounds(place.bounds);
          if (place.maximized && !hidden) await windowManager.maximize();
        }
      });
      windowManager.addListener(window);
      return window;
    } on Object catch (e) {
      // The native window keeps its defaults (runner/main.cpp,
      // my_application.cc).
      Log.w('window', 'window manager unavailable', e);
      return null;
    }
  }

  void _later() {
    _save?.cancel();
    _save = Timer(settle, () => unawaited(_store()));
  }

  Future<void> _store() async {
    try {
      final maximized = await windowManager.isMaximized();
      // A maximised window keeps the place it goes back to.
      final kept = WindowPlace.parse(_prefs.getString(prefsKey));
      final bounds = maximized && kept != null
          ? kept.bounds
          : await windowManager.getBounds();
      await _prefs.setString(
        prefsKey,
        WindowPlace(bounds, maximized: maximized).format(),
      );
    } on Object catch (e) {
      Log.w('window', 'place not saved', e);
    }
  }

  /// Brings the window forward (an alert was tapped).
  Future<void> focus() async {
    try {
      if (await windowManager.isMinimized()) await windowManager.restore();
      await windowManager.show();
      await windowManager.focus();
    } on Object catch (e) {
      Log.w('window', 'could not bring the window forward', e);
    }
  }

  @override
  void onWindowResized() => _later();

  @override
  void onWindowMoved() => _later();

  @override
  void onWindowMaximize() => _later();

  @override
  void onWindowUnmaximize() => _later();

  void dispose() {
    _save?.cancel();
    windowManager.removeListener(this);
  }
}
