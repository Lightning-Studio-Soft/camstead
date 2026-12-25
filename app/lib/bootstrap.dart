import 'dart:async';

import 'package:app_links/app_links.dart';
import 'package:camstead/app.dart';
import 'package:camstead/app/modules.dart';
import 'package:camstead/app/router.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/desktop/desktop_hub_tray.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/desktop/desktop_window.dart';
import 'package:camstead/core/desktop/keyring.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/links/incoming_links.dart';
import 'package:camstead/core/lock/app_unlocked.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/network/network_reconnect.dart';
import 'package:camstead/core/network/network_watch.dart';
import 'package:camstead/core/platform/linux_sound.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_launch.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/push/alert_picture.dart';
import 'package:camstead/core/push/alert_routes.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/push/push_share.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/core/push/socket_alerts.dart';
import 'package:camstead/core/push/unified_push.dart';
import 'package:camstead/core/remote/remote_ice.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/updates/app_updates.dart';
import 'package:camstead/features/admin/data/hub_zone_seeder.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/cloud_recording/data/phone_hub_keys.dart';
import 'package:camstead/features/doorbell/data/ring_pages.dart';
import 'package:camstead/features/doorbell/data/ring_pictures.dart';
import 'package:camstead/features/doorbell/presentation/cubit/ring_cubit.dart';
import 'package:camstead/features/homes/data/hub_account_sync.dart';
import 'package:camstead/features/homes/presentation/cubit/settings_sync_cubit.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/pairing/data/pending_pair_watcher.dart';
import 'package:camstead/features/plans/data/hub_plan_sync.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:firebase_core/firebase_core.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:video_player_media_kit/video_player_media_kit.dart';

/// Registers core + features, loads the theme and the paired hubs, and
/// returns the root widget. Used by [bootstrap] and by whole-app tests.
Future<Widget> prepareApp(
  Env env, {
  CoreOverrides overrides = const CoreOverrides(),
  String? initialLocation,
}) async {
  final getIt = GetIt.I;
  final caps = PlatformCaps.current;
  // Push: Android with or without Firebase, iOS when the build has its
  // Firebase identifiers.
  final iosPush =
      caps.fcmPush && caps.isIOS && env.pushEnabled && env.firebaseIos.isSet;
  final push = (caps.fcmPush && caps.isAndroid) || iosPush;
  // Whether an alert started the app: asked now, answered long before the
  // push service below needs it.
  final launchedBy = push ? AlertLaunch.ask() : null;
  // Clips on Linux play through the system's libmpv (ADR 0109); macOS and
  // Windows keep video_player's own (AVFoundation, Media Foundation).
  if (caps.isLinux && caps.native) {
    VideoPlayerMediaKit.ensureInitialized(linux: true);
  }
  // Before anything opens WebRTC (a hub away from home connects in
  // HubSessions.load): a Linux with no sound server gets a stand-in, or
  // libwebrtc would stop the app at its first peer connection.
  final soundCheck = caps.isLinux && caps.native
      ? LinuxSound.system().prepare()
      : Future.value(const ComputerSound());
  await registerCore(getIt, env: env, overrides: overrides);
  registerFeatureModules(getIt);
  // Theme before the first frame (no flash of the wrong theme), hubs
  // before the router picks Welcome or Cameras. No network here.
  await getIt<ThemeCubit>().load();
  // "Just this phone": its hub runs inside the app, so it starts before
  // the app connects to it.
  final phoneHub = getIt<PhoneHub>();
  // It keeps the account's clip keys in memory only (ADR 0035): they're
  // given again each time it starts or becomes the active hub.
  if (env.accountsEnabled && phoneHub.available) getIt<PhoneHubKeys>().start();
  // Camera time from the hub (ADR 0043): a hub with no zone, and the hub
  // inside the app, get this phone's.
  getIt<HubZoneSeeder>().start();
  // Linux keeps the keys in the Secret Service (ADR 0109): without one,
  // the keyring page shows until it answers, and the hubs load then. The
  // hub inside the app keeps its key there too, so this comes first.
  final keyring = KeyringStatus(
    secrets: getIt<SecretStore>(),
    needed: caps.isLinux && caps.native,
  );
  await keyring.check();
  final sound = await soundCheck;
  if (!getIt.isRegistered<ComputerSound>()) {
    getIt.registerSingleton<ComputerSound>(sound);
  }
  if (!getIt.isRegistered<KeyringStatus>()) {
    getIt.registerSingleton<KeyringStatus>(keyring);
  }
  Future<void> startPhoneHub() async {
    if (!phoneHub.available || phoneHub.hubId == null) return;
    try {
      await phoneHub.start();
    } on Object catch (e) {
      Log.w('phone-hub', 'did not start', e);
    }
  }

  await startPhoneHub();
  // The phone's network coming back, or another one, and the app back in
  // front: the cameras are tried again at once (ADR 0048).
  final network = getIt<NetworkWatch>();
  unawaited(network.start());
  if (!getIt.isRegistered<NetworkReconnect>()) {
    getIt.registerSingleton<NetworkReconnect>(
      NetworkReconnect(
        watch: network,
        phone: phoneHub,
        sessions: getIt<HubSessions>(),
      )..start(),
      dispose: (r) => unawaited(r.dispose()),
    );
  }
  // iOS can close its port while the app is in the background: check it,
  // and restart it if needed, whenever the app comes back.
  if (!getIt.isRegistered<AppLifecycleListener>()) {
    getIt.registerSingleton<AppLifecycleListener>(
      AppLifecycleListener(
        onResume: () {
          if (phoneHub.available && phoneHub.hubId != null) {
            unawaited(phoneHub.revive());
          }
          network.resumed();
        },
      ),
      dispose: (l) => l.dispose(),
    );
  }
  var waiting = false;
  if (keyring.ok) {
    await getIt<HubSessions>().load();
    // An access request this phone waits on (ADR 0107): checked once a
    // minute, and with no hub yet the pair screen opens to wait on it.
    waiting = await getIt<PendingPairWatcher>().start();
  }
  // App lock: locked from the first frame when it's on. Its secrets are
  // in the keyring too: without one it loads once the keyring answers,
  // before the keyring page lets the app go on.
  if (keyring.ok) await getIt<AppLockCubit>().load();
  // Settings sync (Plus): the account's appearance, when it's on.
  if (env.accountsEnabled && keyring.ok) {
    unawaited(getIt<SettingsSyncCubit>().start());
  }
  getIt.registerSingleton<GoRouter>(
    buildRouter(
      sessions: getIt<HubSessions>(),
      env: env,
      initialLocation:
          initialLocation ??
          (waiting && !getIt<HubSessions>().hasHub ? AppRoutes.pair : null),
      keyring: keyring.needed ? keyring : null,
      onKeyringBack: () async {
        await getIt<AppLockCubit>().load();
        // The hub inside the app has its key again.
        await startPhoneHub();
        await getIt<HubSessions>().load();
        await getIt<PendingPairWatcher>().start();
        if (env.accountsEnabled) {
          unawaited(getIt<SettingsSyncCubit>().start());
        }
      },
    ),
  );
  // Push. Android: UnifiedPush when a distributor is installed (no Google,
  // no Camstead server), else FCM when the build has it. iOS: FCM when the
  // build has it and its Firebase identifiers.
  if (push) {
    final sessions = getIt<HubSessions>();
    final clock = getIt<AppClock>().clock;
    var launch = await launchedBy;
    if (launch == null && iosPush) launch = await AlertLaunch.ask();
    final service = PushService(
      sessions: sessions,
      store: getIt<HubStore>(),
      cipher: PushCipher(getIt<SecretStore>(), clock: clock),
      fcm: env.pushEnabled,
      unifiedPush: caps.unifiedPush ? UnifiedPushChannel() : null,
      share: iosPush ? PushShare.keychain() : null,
      firebaseOptions: iosPush
          ? FirebaseOptions(
              apiKey: env.firebaseIos.apiKey,
              appId: env.firebaseIos.appId,
              messagingSenderId: env.firebaseIos.senderId,
              projectId: env.firebaseIos.projectId,
            )
          : null,
      openHub: (hub, token) => RealHubRepository(
        hub: hub,
        token: token,
        onDevice: phoneHub.hubId == hub.id,
        revive: phoneHub.revive,
        openRemote: (to) => RemoteSession.open(
          hub: to.hub,
          identity: getIt<DeviceIdentity>(),
          clock: clock,
          rendezvous: to.rendezvous,
          iceServers: to.iceServers,
        ),
        defaultHelperUrl: env.rendezvousUrl,
        resolveRendezvous: discoverRendezvous,
        fetchIce: (hub, rendezvous) => fetchRemoteIce(
          hub: hub,
          identity: getIt<DeviceIdentity>(),
          clock: clock,
          rendezvous: rendezvous,
        ),
        iceStore: getIt<HubStore>(),
        clock: clock,
      ),
      onTap: (open) => unawaited(openAlert(open)),
      launch: launch,
    );
    getIt.registerSingleton<PushService>(service, dispose: (s) => s.dispose());
    // iOS alerts never reach Dart in the background: the extension shows them.
    if (caps.isAndroid && env.pushEnabled) {
      FirebaseMessaging.onBackgroundMessage(receiveBackgroundPush);
    }
    service.start();
    if (launch != null) {
      // A locked app shows its lock at once; openAlert waits for the person.
      final opens = service.opensAtLaunch();
      openFromLaunch(
        hold: !getIt<AppLockCubit>().state.locked,
        open: () async {
          final open = await opens;
          return open != null && await openAlert(open);
        },
        onTop: () => getIt<GoRouter>().canPop(),
      );
    }
  }
  // The ring's sound, this phone's own (ADR 0119): phones only. iOS shares
  // its name with the notification extension; Android rings on a channel
  // made for it.
  if (caps.mobile && !getIt.isRegistered<RingSounds>()) {
    getIt.registerSingleton<RingSounds>(
      RingSounds(
        store: RingSoundStore(getIt<SecretStore>()),
        channels: caps.isAndroid
            ? () => FlutterLocalNotificationsPlugin()
                  .resolvePlatformSpecificImplementation<
                    AndroidFlutterLocalNotificationsPlugin
                  >()
            : null,
        onChanged: () async {
          if (getIt.isRegistered<PushService>()) {
            await getIt<PushService>().updateShare();
          }
        },
      ),
    );
  }
  // "Allow notifications", asked only after the app says why.
  if (!getIt.isRegistered<AlertPermission>()) {
    getIt.registerSingleton<AlertPermission>(
      PlatformAlertPermission(
        push: getIt.isRegistered<PushService>() ? getIt<PushService>() : null,
      ),
    );
  }
  // Computers (ADR 0109): alerts from the active hub's live updates while
  // the app runs (no push there).
  if (caps.socketAlerts && !getIt.isRegistered<SocketAlerts>()) {
    getIt.registerSingleton<SocketAlerts>(
      SocketAlerts(
        sessions: getIt<HubSessions>(),
        sink: DesktopAlertSink(),
        onTap: (open) => unawaited(openAlert(open)),
      ),
      dispose: (a) => unawaited(a.dispose()),
    );
    unawaited(getIt<SocketAlerts>().start());
  }
  // camstead:// links: from the browser on a computer (ADR 0109), and on a
  // phone from the camera app that scanned a hub's QR code.
  if (caps.native && !getIt.isRegistered<IncomingLinks>()) {
    getIt.registerSingleton<IncomingLinks>(
      IncomingLinks(
        links: AppLinks().uriLinkStream,
        open: (route) => unawaited(() async {
          // A link that started the app comes before its first screen: pushed
          // then, the router's first location replaced it (Android, cold).
          await WidgetsBinding.instance.waitUntilFirstFrameRasterized;
          await getIt<AppUnlocked>().wait();
          openRoute(getIt<GoRouter>(), route);
        }()),
      )..start(),
      dispose: (l) => unawaited(l.dispose()),
    );
  }
  // A computer as the hub (ADR 0109): the tray's Open, Pair a phone and
  // Quit; a launch at login stays hidden only while it's the hub.
  if (getIt.isRegistered<DesktopShell>() &&
      !getIt.isRegistered<DesktopHubTray>()) {
    final shell = getIt<DesktopShell>();
    final tray = DesktopHubTray(
      shell: shell,
      phone: phoneHub,
      sessions: getIt<HubSessions>(),
      pairRoute: SettingsPaths.pairPhone,
      open: (route) => unawaited(getIt<GoRouter>().push<void>(route)),
    )..start();
    getIt.registerSingleton<DesktopHubTray>(
      tray,
      dispose: (t) => unawaited(t.dispose()),
    );
    if (await shell.launchedHidden()) {
      // A login item left from before: it isn't the hub any more.
      if (phoneHub.home) {
        tray.startedHidden = true;
      } else {
        await shell.showWindow();
      }
    }
  }
  // A direct download (computers): the last "Update available" answer at
  // once, then the site's release.json at most once a day.
  getIt<AppUpdates>().start();
  // Purchases: the store re-sends what a closed app missed (an interrupted
  // purchase, Ask to Buy) as soon as someone listens, so listen from launch.
  // Whatever changes the plan, the account's hubs are told to ask for it.
  if (env.accountsEnabled) getIt<HubPlanSync>().start();
  // Each hub hears whose phone this is, so the person can come back on a
  // new one by signing in (ADR 0126).
  if (env.accountsEnabled) getIt<HubAccountSync>().start();
  return const CamsteadApp();
}

/// A tap on an alert (a push, or a computer's local one): its hub becomes
/// the active one, then its event, its camera answering (a ring), or its
/// access requests open. False when it opened nothing.
Future<bool> openAlert(PushOpen open) async {
  final getIt = GetIt.I;
  if (getIt.isRegistered<AppUnlocked>()) {
    await getIt<AppUnlocked>().wait();
  }
  final sessions = getIt<HubSessions>();
  // A forgotten hub's alert opens nothing.
  if (!sessions.hubs.any((h) => h.id == open.hubId)) return false;
  // The alert's own picture from the helper at once, while the hub is
  // reached: a ring's for its camera's page, an event's for its page.
  final bytes = alertPicture(
    open,
    helper: (hubId) => helperOf(getIt<HubStore>(), hubId),
  );
  if (bytes != null) {
    if (open case AnswerRing(:final event)
        when getIt.isRegistered<RingPictures>()) {
      getIt<RingPictures>().put(event.cameraId, bytes);
    } else if (open case OpenEvent(:final event)
        when getIt.isRegistered<EventThumbs>()) {
      getIt<EventThumbs>().preview(open.hubId, event.id, bytes);
    }
  }
  await sessions.switchTo(open.hubId);
  if (open is AnswerRing) {
    Log.i('push', 'ring opened: ${open.talk ? 'Answer' : 'the alert'}');
  }
  // Away from home: the home network and the helper at once (ADR 0125).
  sessions.active?.hurry();
  // Answered from the alert: the in-app ring sheet goes too.
  if (open case AnswerRing(:final event) when getIt.isRegistered<RingCubit>()) {
    getIt<RingCubit>().handled(event.id);
  }
  // A computer's window comes forward first (ADR 0109).
  if (getIt.isRegistered<DesktopWindow>()) {
    await getIt<DesktopWindow>().focus();
  }
  // Alert after alert replaces the screen the last one opened.
  switch (open) {
    // A doorbell ring (ADR 0023): Answer talks at once; the alert itself
    // shows the door first, Talk and Dismiss over it (2026-12-17).
    case AnswerRing(:final event, :final talk):
      alertRoutes.open(
        AppRoutes.camera(event.cameraId, answer: talk, ring: !talk),
      );
    case OpenEvent(:final event, :final cameraName):
      alertRoutes.open(
        AppRoutes.event(event.id),
        extra: EventRouteArgs(
          event: event,
          heroScope: 'push',
          cameraName: cameraName,
        ),
      );
    // "Alert settings" under an alert: that camera's alerts.
    case OpenCameraAlerts(:final cameraId):
      alertRoutes.open(AlertsPaths.camera(cameraId));
    case OpenAlerts():
      alertRoutes.open(AlertsPaths.alerts);
    // Someone asks to join (ADR 0107).
    case OpenPairRequests():
      alertRoutes.open(SharingPaths.requests);
  }
  return true;
}

/// Where alert taps go ([openAlert]).
final alertRoutes = AlertRoutes(
  () => GetIt.I<GoRouter>(),
  ringToPage: (cameraId, {required talk, required spot}) =>
      GetIt.I.isRegistered<RingPages>() &&
      GetIt.I<RingPages>().tap(cameraId, talk: talk, spot: spot),
);

Future<void> bootstrap(Env env) async {
  WidgetsFlutterBinding.ensureInitialized();
  final app = await prepareApp(env);
  // The window's size and place before its first frame (Windows, Linux).
  final window = await DesktopWindow.setUp(
    GetIt.I<LocalPrefs>(),
    hidden:
        GetIt.I.isRegistered<DesktopHubTray>() &&
        GetIt.I<DesktopHubTray>().startedHidden,
  );
  if (window != null) {
    GetIt.I.registerSingleton<DesktopWindow>(
      window,
      dispose: (w) => w.dispose(),
    );
  }
  runApp(app);
}
