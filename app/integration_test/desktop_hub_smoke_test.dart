import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:crypto/crypto.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';
import 'package:window_manager/window_manager.dart';

import 'support.dart';

/// The desktop app as the hub (ADR 0109) on any computer, with no camera
/// and no second app: This computer makes it the hub; a phone is played by
/// plain HTTPS from here (`POST /v1/pair` with the hub's own pairing link,
/// as a phone that scanned Pair a phone's QR: it asks to join, ADR 0107);
/// the request is approved in People and the phone's token then works; the
/// window closes and the hub keeps answering; the window comes back.
/// What it prints: the hub, the login item, the tray (macOS, Windows,
/// Linux). CLEAN_UP=true turns the hub off and erases it at the end (a
/// person's own computer keeps no login item from a test).
const cleanUp = bool.fromEnvironment('CLEAN_UP');

/// MEMORY_SECRETS=true keeps the tokens and the hub's key in memory: a
/// Mac's login keychain is locked to a process started over SSH
/// (errSecInteractionNotAllowed), so journeys run that way there.
const memorySecrets = bool.fromEnvironment('MEMORY_SECRETS');

/// NO_FIREWALL=true: Windows' firewall rules aren't asked for (no
/// administrator prompt on a person's own screen, no system-wide rule);
/// Settings → Hub then says Not allowed. The rest of the shell is the
/// runner's own.
const noFirewall = bool.fromEnvironment('NO_FIREWALL');

class NoFirewallShell implements DesktopShell {
  NoFirewallShell(this._shell);
  final DesktopShell _shell;

  @override
  Stream<TrayAction> get actions => _shell.actions;
  @override
  Future<bool> setTray(TrayMenu? menu) => _shell.setTray(menu);
  @override
  Future<LoginItemState> setOpenAtLogin({required bool on}) =>
      _shell.setOpenAtLogin(on: on);
  @override
  Future<LoginItemState> openAtLogin() => _shell.openAtLogin();
  @override
  Future<void> setKeepRunning({required bool on}) =>
      _shell.setKeepRunning(on: on);
  @override
  Future<bool> setKeepAwake({required bool on}) => _shell.setKeepAwake(on: on);
  @override
  Future<bool> launchedHidden() => _shell.launchedHidden();
  @override
  Future<void> showWindow() => _shell.showWindow();
  @override
  Future<void> closeWindow() => _shell.closeWindow();
  @override
  Future<void> quit() => _shell.quit();
  @override
  Future<void> openLoginItemSettings() => _shell.openLoginItemSettings();
  @override
  Future<bool> allowIncoming({
    required int tcpPort,
    required int udpPort,
  }) async {
    debugPrint('CAMSTEAD_RESULT firewall not asked (NO_FIREWALL)');
    return false;
  }
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'this computer becomes the hub and lets a phone in through a request',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      await launchApp(
        tester,
        secrets: memorySecrets ? MemorySecretStore() : null,
        hubKeyVault: memorySecrets ? MemoryHubKeyVault() : null,
        desktopShell: noFirewall
            ? NoFirewallShell(ChannelDesktopShell())
            : null,
      );
      final caps = PlatformCaps.current;
      final phone = GetIt.I<PhoneHub>();
      debugPrint(
        'CAMSTEAD_RESULT platform ${caps.os.name}, hub library '
        '${phone.available ? 'loads' : 'missing'}, can be the hub ${phone.canBeHome}',
      );
      expect(phone.canBeHome, isTrue);
      final sessions = GetIt.I<HubSessions>();
      if (sessions.isDemo) await sessions.leaveDemo();

      // A hub left by an earlier run (its tokens may be gone with
      // MEMORY_SECRETS): erased first, its login item and tray with it,
      // so the journey starts from Welcome.
      if (phone.hubId case final id?) {
        if (sessions.hubs.any((h) => h.id == id)) await sessions.forget(id);
        await phone.erase();
        debugPrint('CAMSTEAD_RESULT erased the hub an earlier run left');
      }
      if (!(phone.home && sessions.activeHub?.id == phone.hubId)) {
        GetIt.I<GoRouter>().go(AppRoutes.welcome);
        await waitFor(tester, find.byKey(const Key('welcome.start')));
        await shot(tester, '01_welcome');
        // Windows says why before it asks for the firewall (os_prompts.dart),
        // macOS before Local Network; Continue asks (none with NO_FIREWALL).
        final explained = await startThisComputer(
          tester,
          onSheet: () => debugPrint(
            'CAMSTEAD_RESULT Private note '
            '${find.byKey(const Key('osPrompt.private')).evaluate().isNotEmpty}',
          ),
        );
        debugPrint('CAMSTEAD_RESULT explained first: $explained');
        await waitUntil(
          tester,
          'this computer is the hub',
          () => phone.home && sessions.activeHub?.id == phone.hubId,
          timeout: const Duration(seconds: 60),
          onTimeout: () => debugPrint(
            'CAMSTEAD_RESULT not the hub: home ${phone.home}, hub '
            '${phone.hubId}, active ${sessions.activeHub?.id}, on screen '
            '${find.byKey(const Key('welcome.foundPair')).evaluate().isNotEmpty ? 'a hub runs here' : '?'}',
          ),
        );
      }
      final info = await phone.start();
      debugPrint(
        'CAMSTEAD_RESULT the hub: ${info.address}, home ${info.home}, '
        'home network ${info.lan.join(' ')}, sealed ${info.sealed}',
      );
      final keepAlive = GetIt.I<HubKeepAlive>();
      final status = await keepAlive.status();
      debugPrint(
        'CAMSTEAD_RESULT keep-alive: running ${status.running}, '
        'login item ${status.loginItem?.name}, tray ${status.tray}',
      );
      GetIt.I<GoRouter>().go(AppRoutes.cameras);
      unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
      await waitFor(tester, find.byKey(const Key('hub.openAtLogin')));
      await pumpFor(tester, const Duration(seconds: 1));
      final asHub = BlocProvider.of<UseAsHubCubit>(
        tester.element(find.byType(HubSettingsView)),
      ).state;
      debugPrint(
        'CAMSTEAD_RESULT Settings → Hub: open at login ${asHub.loginItem?.name}, '
        'tray ${asHub.tray}, firewall ${asHub.incoming}',
      );
      await shot(tester, '02_hub_settings');

      // A phone that scanned the QR: it asks with a token of its own.
      final link = PairLink.parse(await phone.pairLink());
      final random = Random.secure();
      List<int> bytes(int n) => [
        for (var i = 0; i < n; i++) random.nextInt(256),
      ];
      final token = base64Url.encode(bytes(32)).replaceAll('=', '');
      final address = link.addresses.first;
      final client = HttpClient()
        ..badCertificateCallback = (cert, _, _) =>
            base64Url
                .encode(sha256.convert(cert.der).bytes)
                .replaceAll('=', '') ==
            link.fingerprint;
      Future<(int, String)> call(
        String method,
        String path, {
        Object? body,
        String? bearer,
      }) async {
        final req = await client.openUrl(
          method,
          Uri.parse('https://$address$path'),
        );
        if (bearer != null) req.headers.set('authorization', 'Bearer $bearer');
        if (body != null) {
          req.headers.contentType = ContentType.json;
          req.write(jsonEncode(body));
        }
        final res = await req.close();
        return (res.statusCode, await res.transform(utf8.decoder).join());
      }

      final (code, asked) = await call(
        'POST',
        '/v1/pair',
        body: {
          'code': link.code,
          'deviceName': 'QA phone',
          'platform': 'android',
          'publicKey': base64Url.encode(bytes(32)).replaceAll('=', ''),
          'requests': 1,
          'tokenHash': sha256.convert(utf8.encode(token)).toString(),
        },
      );
      debugPrint('CAMSTEAD_RESULT a phone asks at $address: HTTP $code');
      expect(code, 202, reason: asked);
      final requestId = (jsonDecode(asked) as Map)['requestId'] as String;

      unawaited(GetIt.I<GoRouter>().push(SharingPaths.requests));
      await waitFor(tester, find.byKey(Key('pairRequests.$requestId')));
      await shot(tester, '03_request');
      await tester.tap(find.byKey(Key('pairRequests.$requestId')));
      await waitFor(tester, find.byKey(const Key('pairRequests.approve')));
      // A short window: the sheet scrolls to its button.
      await tester.ensureVisible(find.byKey(const Key('pairRequests.approve')));
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.byKey(const Key('pairRequests.approve')));
      await waitUntil(
        tester,
        'the request answered',
        () => find.byKey(Key('pairRequests.$requestId')).evaluate().isEmpty,
      );
      final (meCode, _) = await call('GET', '/v1/cameras', bearer: token);
      debugPrint("CAMSTEAD_RESULT approved; the phone's token: HTTP $meCode");
      expect(meCode, 200);

      // The window closes (its close button); the app and the hub keep
      // running; the tray's Open (here the same call) brings it back.
      final shell = GetIt.I<DesktopShell>();
      GetIt.I<GoRouter>().go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));
      await windowManager.ensureInitialized();
      await windowManager.close();
      Future<bool> visible({required bool want}) async {
        final end = DateTime.now().add(const Duration(seconds: 10));
        while (DateTime.now().isBefore(end)) {
          // No frames come while the window is hidden: pumping would wait.
          await Future<void>.delayed(const Duration(milliseconds: 300));
          if (await windowManager.isVisible() == want) return true;
        }
        return false;
      }

      expect(
        await visible(want: false),
        isTrue,
        reason: 'the close button hides it',
      );
      final (hubCode, _) = await call('GET', '/v1/hub');
      debugPrint(
        'CAMSTEAD_RESULT window closed: hidden, the hub answers: HTTP $hubCode',
      );
      expect(hubCode, 200);
      await shell.showWindow();
      expect(await visible(want: true), isTrue);
      debugPrint('CAMSTEAD_RESULT the window is back');
      await shot(tester, '04_back');
      client.close(force: true);
      // On someone's own computer: no login item or hub left behind.
      if (cleanUp) {
        await phone.setHome(home: false);
        final after = await GetIt.I<DesktopShell>().openAtLogin();
        await sessions.forget(phone.hubId!);
        await phone.erase();
        debugPrint('CAMSTEAD_RESULT cleaned up: login item ${after.name}');
      }
    },
  );
}
