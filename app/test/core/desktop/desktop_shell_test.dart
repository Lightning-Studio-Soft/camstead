import 'dart:io';

import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

/// A computer's shell for the desktop hub (ADR 0109): the runners' channel,
/// Linux's autostart file and its sleep inhibitor.
void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('camstead/desktop_hub');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;

  group('the runners channel', () {
    late List<MethodCall> calls;
    late Object? Function(MethodCall) answer;

    setUp(() {
      calls = [];
      answer = (_) => null;
      messenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call);
        return answer(call);
      });
    });
    tearDown(() => messenger.setMockMethodCallHandler(channel, null));

    test('the tray: its words go, a desktop without one says false', () async {
      final shell = ChannelDesktopShell(
        caps: const PlatformCaps(AppOs.windows),
      );
      answer = (c) => c.method == 'setTray' && c.arguments != null;
      expect(
        await shell.setTray(
          const TrayMenu(tooltip: 't', open: 'o', pairPhone: 'p', quit: 'q'),
        ),
        isTrue,
      );
      expect(calls.single.arguments, {
        'tooltip': 't',
        'open': 'o',
        'pair': 'p',
        'quit': 'q',
      });
      expect(await shell.setTray(null), isFalse);
    });

    test('the login item: the runner states', () async {
      final shell = ChannelDesktopShell(caps: const PlatformCaps(AppOs.macos));
      for (final (raw, state) in [
        ('on', LoginItemState.on),
        ('approval', LoginItemState.needsApproval),
        ('off', LoginItemState.off),
        ('unavailable', LoginItemState.unavailable),
        (null, LoginItemState.unavailable),
      ]) {
        answer = (_) => raw;
        expect(await shell.openAtLogin(), state, reason: '$raw');
      }
      answer = (_) => 'on';
      expect(await shell.setOpenAtLogin(on: true), LoginItemState.on);
      expect(calls.last.method, 'setOpenAtLogin');
      expect(calls.last.arguments, isTrue);
    });

    test('the tray menu taps come back as actions', () async {
      final shell = ChannelDesktopShell(caps: const PlatformCaps(AppOs.linux));
      final got = <TrayAction>[];
      final sub = shell.actions.listen(got.add);
      for (final a in ['open', 'pair', 'quit', 'other']) {
        await messenger.handlePlatformMessage(
          channel.name,
          const StandardMethodCodec().encodeMethodCall(MethodCall('tray', a)),
          (_) {},
        );
      }
      await pumpEventQueue();
      expect(got, [TrayAction.open, TrayAction.pairPhone, TrayAction.quit]);
      await sub.cancel();
    });

    test('the firewall is Windows only; elsewhere nothing to ask', () async {
      answer = (_) => true;
      final windows = ChannelDesktopShell(
        caps: const PlatformCaps(AppOs.windows),
      );
      expect(await windows.allowIncoming(tcpPort: 8443, udpPort: 8555), isTrue);
      expect(calls.single.arguments, {'tcp': 8443, 'udp': 8555});
      calls.clear();
      final mac = ChannelDesktopShell(caps: const PlatformCaps(AppOs.macos));
      expect(await mac.allowIncoming(tcpPort: 8443, udpPort: 8555), isTrue);
      expect(calls, isEmpty);
    });

    test('no runner (an older build): nothing, never a throw', () async {
      messenger.setMockMethodCallHandler(channel, null);
      final shell = ChannelDesktopShell(
        caps: const PlatformCaps(AppOs.windows),
      );
      expect(await shell.launchedHidden(), isFalse);
      expect(await shell.openAtLogin(), LoginItemState.unavailable);
      await shell.showWindow();
    });
  });

  group('Linux autostart', () {
    late Directory home;
    setUp(() => home = Directory.systemTemp.createTempSync('cs-autostart'));
    tearDown(() => home.deleteSync(recursive: true));

    test('an XDG autostart entry that starts it hidden', () async {
      final a = LinuxAutostart(
        env: {'HOME': home.path},
        executable: '/opt/Camstead App/camstead',
      );
      expect(a.dir, '${home.path}/.config/autostart');
      expect(await a.state(), LoginItemState.off);
      expect(await a.set(on: true), LoginItemState.on);
      final text = File('${a.dir}/${LinuxAutostart.fileName}')
          .readAsStringSync();
      expect(text, contains('[Desktop Entry]'));
      expect(text, contains('Exec="/opt/Camstead App/camstead" --hidden'));
      expect(text, contains('X-GNOME-Autostart-enabled=true'));
      expect(await a.set(on: false), LoginItemState.off);
      expect(File('${a.dir}/${LinuxAutostart.fileName}').existsSync(), isFalse);
    });

    test(
      'XDG_CONFIG_HOME, an AppImage, another copy, a disabled entry',
      () async {
        final a = LinuxAutostart(
          env: {
            'HOME': '/nowhere',
            'XDG_CONFIG_HOME': '${home.path}/cfg',
            'APPIMAGE': r'/home/me/Apps/Cam$tead "x".AppImage',
          },
          executable: '/tmp/.mount_x/camstead',
        );
        expect(a.dir, '${home.path}/cfg/autostart');
        expect(a.executable, r'/home/me/Apps/Cam$tead "x".AppImage');
        expect(
          LinuxAutostart.quote(a.executable),
          r'"/home/me/Apps/Cam\$tead \"x\".AppImage"',
        );
        await a.set(on: true);
        expect(await a.state(), LoginItemState.on);
        // Another copy of the app wrote it: not this one's.
        final other = LinuxAutostart(
          env: {'XDG_CONFIG_HOME': '${home.path}/cfg'},
          executable: '/usr/bin/camstead',
        );
        expect(await other.state(), LoginItemState.off);
        // The desktop's own switch turned it off.
        final file = File('${a.dir}/${LinuxAutostart.fileName}');
        file.writeAsStringSync(
          file.readAsStringSync().replaceFirst(
            'X-GNOME-Autostart-enabled=true',
            'X-GNOME-Autostart-enabled=false',
          ),
        );
        expect(await a.state(), LoginItemState.needsApproval);
      },
    );

    test('no home: unavailable', () async {
      final a = LinuxAutostart(env: const {}, executable: '/x');
      expect(a.dir, isNull);
      expect(await a.set(on: true), LoginItemState.unavailable);
    });
  });

  group('Linux keep awake', () {
    test('logind holds sleep and idle while this app lives', () async {
      expect(LinuxKeepAwake.args(42), [
        '--what=sleep:idle',
        '--who=Camstead',
        '--why=This computer is the hub',
        '--mode=block',
        'tail',
        '--pid=42',
        '-f',
        '/dev/null',
      ]);
    });

    test('no systemd-inhibit, or one that ends at once: not held', () async {
      final missing = LinuxKeepAwake(
        start: (_, _) async =>
            throw const ProcessException('systemd-inhibit', []),
      );
      expect(await missing.set(on: true), isFalse);
      final refused = LinuxKeepAwake(
        start: (_, _) => Process.start('false', const []),
      );
      expect(await refused.set(on: true), isFalse);
    });

    test('a running inhibitor is held, then let go', () async {
      final started = <Process>[];
      final k = LinuxKeepAwake(
        start: (_, _) async {
          // Something that runs until it's stopped, on any host the
          // tests run on (Windows has no sleep).
          final p = Platform.isWindows
              ? await Process.start('ping', const ['-n', '31', '127.0.0.1'])
              : await Process.start('sleep', const ['30']);
          started.add(p);
          return p;
        },
      );
      expect(await k.set(on: true), isTrue);
      expect(await k.set(on: true), isTrue, reason: 'one inhibitor');
      expect(started, hasLength(1));
      expect(await k.set(on: false), isFalse);
      expect(
        await started.single.exitCode.timeout(const Duration(seconds: 5)),
        isNot(0),
      );
    });
  });
}
