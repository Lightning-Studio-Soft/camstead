import 'dart:async';
import 'dart:io';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:flutter/services.dart';

/// What a tray (or menu bar) item's menu asked.
enum TrayAction { open, pairPhone, quit }

/// Opening the app when the computer starts (ADR 0109, the desktop hub).
enum LoginItemState {
  /// It opens at login.
  on,

  /// Registered, but the person must allow it: macOS's Login Items, or
  /// Windows' Startup apps where it was turned off.
  needsApproval,
  off,

  /// Not on this computer (macOS before 13).
  unavailable,
}

/// The tray menu's words, from the app's strings.
class TrayMenu {
  const TrayMenu({
    required this.tooltip,
    required this.open,
    required this.pairPhone,
    required this.quit,
  });

  final String tooltip;
  final String open;
  final String pairPhone;
  final String quit;

  Map<String, String> toMap() => {
    'tooltip': tooltip,
    'open': open,
    'pair': pairPhone,
    'quit': quit,
  };
}

/// What the computer's own shell does for the desktop hub (ADR 0109):
/// the tray or menu-bar item, opening at login, closing the window without
/// quitting, keeping the computer awake, the firewall. The runners
/// implement it (`macos/Runner/DesktopHub.swift`,
/// `windows/runner/desktop_hub.cpp`, `linux/runner/desktop_hub.cc`) on the
/// `camstead/desktop_hub` channel; Linux's autostart file is written here.
abstract interface class DesktopShell {
  /// The tray menu's taps.
  Stream<TrayAction> get actions;

  /// Shows the tray item with [menu], or removes it (null). False when
  /// this desktop shows none (GNOME without the AppIndicator extension).
  Future<bool> setTray(TrayMenu? menu);

  /// Opens the app at login, hidden (`--hidden`), or not.
  Future<LoginItemState> setOpenAtLogin({required bool on});
  Future<LoginItemState> openAtLogin();

  /// Closing the window hides it instead of quitting (the hub keeps
  /// running in the tray).
  Future<void> setKeepRunning({required bool on});

  /// The computer doesn't sleep while [on]. False when it can't be held.
  Future<bool> setKeepAwake({required bool on});

  /// This launch was at login: no window until the person opens it.
  Future<bool> launchedHidden();

  /// Brings the window back (and the Dock icon on a Mac).
  Future<void> showWindow();

  /// The window's close button (a Mac's ⌘W): it hides while this
  /// computer is the hub, else the app quits.
  Future<void> closeWindow();

  /// Quits for real.
  Future<void> quit();

  /// The system's page for login items (a Mac's "needs approval").
  Future<void> openLoginItemSettings();

  /// Windows: inbound rules for the hub's ports, asking for an
  /// administrator once. True when allowed (or nothing to do here).
  Future<bool> allowIncoming({required int tcpPort, required int udpPort});
}

/// The runners' side.
class ChannelDesktopShell implements DesktopShell {
  ChannelDesktopShell({
    PlatformCaps? caps,
    LinuxAutostart? autostart,
    MethodChannel channel = const MethodChannel('camstead/desktop_hub'),
  }) : _caps = caps ?? PlatformCaps.current,
       _autostart = autostart ?? LinuxAutostart(),
       _channel = channel {
    _channel.setMethodCallHandler(_fromNative);
  }

  final PlatformCaps _caps;
  final LinuxAutostart _autostart;
  final MethodChannel _channel;
  final _actions = StreamController<TrayAction>.broadcast();

  @override
  Stream<TrayAction> get actions => _actions.stream;

  Future<Object?> _fromNative(MethodCall call) async {
    if (call.method != 'tray') return null;
    final action = switch (call.arguments) {
      'open' => TrayAction.open,
      'pair' => TrayAction.pairPhone,
      'quit' => TrayAction.quit,
      _ => null,
    };
    if (action != null) _actions.add(action);
    return null;
  }

  Future<T?> _call<T>(String method, [Object? args]) async {
    try {
      return await _channel.invokeMethod<T>(method, args);
    } on MissingPluginException {
      return null;
    } on PlatformException catch (e) {
      Log.w('desktop-hub', '$method failed', e);
      return null;
    }
  }

  @override
  Future<bool> setTray(TrayMenu? menu) async =>
      await _call<bool>('setTray', menu?.toMap()) ?? false;

  /// The runner's answer; `error:<why>` when the system refused (logged).
  static LoginItemState _state(String? raw) {
    if (raw != null && raw.startsWith('error:')) {
      Log.w('desktop-hub', 'login item refused: ${raw.substring(6)}');
    }
    return switch (raw) {
      'on' => LoginItemState.on,
      'approval' => LoginItemState.needsApproval,
      'off' => LoginItemState.off,
      _ => LoginItemState.unavailable,
    };
  }

  @override
  Future<LoginItemState> setOpenAtLogin({required bool on}) async {
    if (_caps.isLinux) return await _autostart.set(on: on);
    return _state(await _call<String>('setOpenAtLogin', on));
  }

  @override
  Future<LoginItemState> openAtLogin() async {
    if (_caps.isLinux) return await _autostart.state();
    return _state(await _call<String>('openAtLogin'));
  }

  @override
  Future<void> setKeepRunning({required bool on}) =>
      _call<void>('setKeepRunning', on);

  @override
  Future<bool> setKeepAwake({required bool on}) async {
    if (_caps.isLinux) return await _awake.set(on: on);
    return await _call<bool>('setKeepAwake', on) ?? false;
  }

  final _awake = LinuxKeepAwake();

  @override
  Future<bool> launchedHidden() async =>
      await _call<bool>('launchedHidden') ?? false;

  @override
  Future<void> showWindow() => _call<void>('showWindow');

  @override
  Future<void> closeWindow() => _call<void>('closeWindow');

  @override
  Future<void> quit() => _call<void>('quit');

  @override
  Future<void> openLoginItemSettings() => _call<void>('openLoginItems');

  @override
  Future<bool> allowIncoming({
    required int tcpPort,
    required int udpPort,
  }) async {
    if (!_caps.isWindows) return true;
    return await _call<bool>('allowIncoming', {
          'tcp': tcpPort,
          'udp': udpPort,
        }) ??
        false;
  }
}

/// Linux: `$XDG_CONFIG_HOME/autostart/com.mycamstead.app.desktop`, which
/// every desktop that follows the XDG autostart spec opens at login
/// (GNOME, KDE, Xfce, Cinnamon…). It starts the app hidden.
class LinuxAutostart {
  LinuxAutostart({Map<String, String>? env, String? executable})
    : _env = env ?? Platform.environment,
      _executable = executable;

  final Map<String, String> _env;
  final String? _executable;

  static const fileName = 'com.mycamstead.app.desktop';

  /// The autostart folder, or null without a home.
  String? get dir {
    final config = _env['XDG_CONFIG_HOME'];
    if (config != null && config.isNotEmpty) return '$config/autostart';
    final home = _env['HOME'];
    if (home == null || home.isEmpty) return null;
    return '$home/.config/autostart';
  }

  /// What starts this app: an AppImage's own file rather than the folder
  /// it mounts for each run.
  String get executable {
    final image = _env['APPIMAGE'];
    if (image != null && image.isNotEmpty) return image;
    return _executable ?? Platform.resolvedExecutable;
  }

  /// The entry's text.
  String entry() =>
      '''
[Desktop Entry]
Type=Application
Name=Camstead
Comment=Keeps the hub running
Exec=${quote(executable)} --hidden
Icon=com.mycamstead.app
Terminal=false
X-GNOME-Autostart-enabled=true
''';

  /// A desktop entry's Exec argument: quoted, with `"`, `` ` ``, `$` and
  /// `\` escaped (the Desktop Entry Specification).
  static String quote(String arg) =>
      '"${arg.replaceAllMapped(RegExp(r'["`$\\]'), (m) => '\\${m[0]}')}"';

  File? get _file => dir == null ? null : File('$dir/$fileName');

  Future<LoginItemState> set({required bool on}) async {
    final file = _file;
    if (file == null) return LoginItemState.unavailable;
    try {
      if (on) {
        await file.parent.create(recursive: true);
        await file.writeAsString(entry());
      } else if (file.existsSync()) {
        await file.delete();
      }
    } on FileSystemException catch (e) {
      Log.w('desktop-hub', 'autostart not written', e);
      return LoginItemState.unavailable;
    }
    return await state();
  }

  Future<LoginItemState> state() async {
    final file = _file;
    if (file == null) return LoginItemState.unavailable;
    if (!file.existsSync()) return LoginItemState.off;
    try {
      final text = await file.readAsString();
      // Another copy of the app (moved, or another AppImage) is still off.
      if (!text.contains('Exec=${quote(executable)} ')) {
        return LoginItemState.off;
      }
      return text.contains('X-GNOME-Autostart-enabled=false') ||
              text.contains('Hidden=true')
          ? LoginItemState.needsApproval
          : LoginItemState.on;
    } on FileSystemException {
      return LoginItemState.off;
    }
  }
}

/// Linux: logind's sleep and idle inhibitor (`systemd-inhibit`) around a
/// `tail --pid` of this app, so it lets go when the app ends, even after a
/// crash. Without logind (no systemd) it can't hold one.
class LinuxKeepAwake {
  LinuxKeepAwake({Future<Process> Function(String, List<String>)? start})
    : _start = start ?? Process.start;

  final Future<Process> Function(String, List<String>) _start;
  Process? _held;

  /// What it runs.
  static List<String> args(int appPid) => [
    '--what=sleep:idle',
    '--who=Camstead',
    '--why=This computer is the hub',
    '--mode=block',
    'tail',
    '--pid=$appPid',
    '-f',
    '/dev/null',
  ];

  Future<bool> set({required bool on}) async {
    if (!on) {
      _held?.kill();
      _held = null;
      return false;
    }
    if (_held != null) return true;
    try {
      final p = await _start('systemd-inhibit', args(pid));
      // It ends at once when logind refuses or isn't there.
      final ended = await p.exitCode
          .then<int?>((code) => code)
          .timeout(const Duration(milliseconds: 600), onTimeout: () => null);
      if (ended != null) {
        Log.w('desktop-hub', 'systemd-inhibit ended ($ended): no keep awake');
        return false;
      }
      _held = p;
      return true;
    } on ProcessException catch (e) {
      Log.w('desktop-hub', 'no systemd-inhibit', e);
      return false;
    }
  }
}
