import 'dart:async';
import 'dart:io' show Directory, Platform;

import 'package:camstead/core/app_info/app_info.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/design/cs_toast.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/desktop/keyring.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/haptics/haptics.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/local_hub_probe.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/legal/legal.dart';
import 'package:camstead/core/network/network_watch.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/presence/geofencer.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/remote/remote_ice.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/remote/rendezvous_memory.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/theme/theme_repository.dart';
import 'package:camstead/core/updates/app_updates.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart' show basicLocaleListResolution;
import 'package:get_it/get_it.dart';
import 'package:path_provider/path_provider.dart';

/// Test overrides for core registrations.
class CoreOverrides {
  const CoreOverrides({
    this.database,
    this.secrets,
    this.prefs,
    this.clock,
    this.appInfo,
    this.sharer,
    this.gallery,
    this.openHub,
    this.demoLatency,
    this.deviceIdentity,
    this.openDemo,
    this.timeZone,
    this.geofencer,
    this.phoneHub,
    this.keepAlive,
    this.network,
    this.desktopShell,
    this.localHub,
    this.hubKeyVault,
    this.updateFetch,
    this.hubCache,
  });

  final AppDatabase? database;
  final SecretStore? secrets;
  final LocalPrefs? prefs;
  final AppClock? clock;
  final AppInfo? appInfo;
  final Sharer? sharer;

  /// Replaces the phone's gallery (downloads of clips and snapshots).
  final GallerySaver? gallery;

  /// Replaces how a paired hub's repository is built (fake HTTPS hubs).
  final HubOpener? openHub;

  /// Demo hub latency (zero in tests).
  final Duration? demoLatency;
  final DeviceIdentity? deviceIdentity;

  /// Replaces the demo hub (tests: pictures read from disk).
  final HubRepository Function()? openDemo;

  /// Replaces the phone's time zone.
  final LocalTimeZone? timeZone;

  /// Replaces the phone's geofences.
  final Geofencer? geofencer;

  /// Replaces the hub built into the app ("Just this phone").
  final PhoneHub? phoneHub;

  /// Replaces the Android service that keeps the hub of the home running.
  final HubKeepAlive? keepAlive;

  /// Replaces the phone's network (connectivity_plus).
  final NetworkSource? network;

  /// Replaces a computer's tray, login item and window (ADR 0109).
  final DesktopShell? desktopShell;

  /// Replaces the look for a hub already running on this computer.
  final LocalHubProbe? localHub;

  /// Replaces where the hub inside the app keeps its key (journeys over
  /// SSH on a Mac, whose keychain is locked there).
  final HubKeyVault? hubKeyVault;

  /// Replaces how a computer reads the newest release (`AppUpdates`).
  final ReleaseFetch? updateFetch;

  /// Replaces what this phone keeps of each hub's reads (ADR 0120).
  final HubCacheStore? hubCache;
}

/// The tray menu's words (no BuildContext there): the app's strings for
/// the computer's language.
TrayMenu trayMenu() {
  final locale = basicLocaleListResolution(
    PlatformDispatcher.instance.locales,
    AppLocalizations.supportedLocales,
  );
  final l = lookupAppLocalizations(locale);
  return TrayMenu(
    tooltip: l.desktopHubTrayTooltip,
    open: l.desktopHubTrayOpen,
    pairPhone: l.desktopHubPairPhone,
    quit: l.desktopHubTrayQuit,
  );
}

/// Registers everything in `lib/core`. Features register after this
/// (`lib/app/modules.dart`) and may resolve any of these types.
Future<void> registerCore(
  GetIt getIt, {
  required Env env,
  CoreOverrides overrides = const CoreOverrides(),
}) async {
  final prefs = overrides.prefs ?? await LocalPrefs.open();
  final clock = overrides.clock ?? AppClock();
  final thumbs = EventThumbs();
  final secrets = overrides.secrets ?? SecureSecretStore();
  final db = overrides.database ?? AppDatabase.open();
  final appInfo = overrides.appInfo ?? await AppInfo.load();
  final caps = PlatformCaps.current;
  LicenseRegistry.addLicense(bundledLicenses);

  // Toasts tap the phone for errors and confirmations (the Settings toggle
  // applies through Haptics.enabled).
  final haptics = Haptics();
  CsToastHost.onShown = (kind) => unawaited(switch (kind) {
    CsToastKind.error => haptics.medium(),
    CsToastKind.success ||
    CsToastKind.reward ||
    CsToastKind.warning => haptics.light(),
    CsToastKind.info => Future<void>.value(),
  });

  final store = HubStore(dao: db.hubsDao, secrets: secrets);
  // What this phone keeps of each hub's reads (ADR 0120); in memory only
  // in tests (a memory database).
  final hubCache =
      overrides.hubCache ??
      HubCacheStore(
        dir: overrides.database != null
            ? null
            : Directory(
                '${(await getApplicationSupportDirectory()).path}/hub-cache',
              ),
        clock: clock.clock,
      );
  // A computer as the hub (ADR 0109): the runner's tray, login item and
  // window.
  final shell =
      overrides.desktopShell ??
      (caps.desktopHub ? ChannelDesktopShell() : null);
  if (shell != null) getIt.registerSingleton<DesktopShell>(shell);
  HubRepository openDemo() => FakeHubRepository(
    clock: clock.clock,
    latency: overrides.demoLatency ?? const Duration(milliseconds: 280),
    liveEvents: env.demoLiveEvents,
  );
  final rendezvous = RendezvousMemory(prefs);
  HubRepository openReal(
    PairedHub hub,
    String token, {
    required void Function(HubAddress) onAddressChanged,
    required void Function() onUnauthorized,
    required void Function(PairedHub) onReachChanged,
  }) => RealHubRepository(
    hub: hub,
    token: token,
    onAddressChanged: onAddressChanged,
    onUnauthorized: onUnauthorized,
    onReachChanged: onReachChanged,
    onDevice: prefs.getString(LocalPrefs.kPhoneHub) == hub.id,
    revive: () => getIt<PhoneHub>().revive(),
    openRemote: (to) => RemoteSession.open(
      hub: to.hub,
      identity: getIt<DeviceIdentity>(),
      clock: clock.clock,
      rendezvous: to.rendezvous,
      iceServers: to.iceServers,
    ),
    defaultHelperUrl: env.rendezvousUrl,
    resolveRendezvous: rendezvous.resolve,
    rediscoverRendezvous: rendezvous.rediscover,
    fetchIce: (hub, rendezvous) => fetchRemoteIce(
      hub: hub,
      identity: getIt<DeviceIdentity>(),
      clock: clock.clock,
      rendezvous: rendezvous,
    ),
    iceStore: store,
    clock: clock.clock,
    cache: hubCache.forHub(hub.id),
  );

  getIt
    ..registerSingleton<Env>(env)
    ..registerSingleton<LocalPrefs>(prefs)
    ..registerSingleton<AppClock>(clock)
    ..registerSingleton<AppInfo>(appInfo)
    // A computer's "Update available" (ADR 0109); started in prepareApp.
    ..registerSingleton<AppUpdates>(
      AppUpdates(
        prefs: prefs,
        clock: clock.clock,
        version: appInfo.version,
        build: int.tryParse(appInfo.build) ?? 0,
        os: caps.os,
        url: caps.updateCheck && env.updateUrl.isNotEmpty
            ? Uri.tryParse(env.updateUrl)
            : null,
        fetch: overrides.updateFetch,
      ),
      dispose: (u) => u.dispose(),
    )
    ..registerSingleton<SecretStore>(secrets)
    ..registerSingleton<AppDatabase>(db, dispose: (d) => unawaited(d.close()))
    ..registerSingleton<Haptics>(haptics)
    ..registerSingleton<Sharer>(
      overrides.sharer ?? (caps.shareSheet ? SystemSharer() : DesktopSharer()),
    )
    ..registerSingleton<GallerySaver>(
      overrides.gallery ??
          (caps.gallery
              ? GalGallerySaver()
              : caps.saveAs && caps.native
              ? FileGallerySaver()
              : const UnavailableGallerySaver()),
    )
    ..registerSingleton<ThemeRepository>(ThemeRepository())
    ..registerSingleton<ThemeCubit>(
      ThemeCubit(repository: getIt<ThemeRepository>(), prefs: prefs),
      dispose: (c) => unawaited(c.close()),
    )
    ..registerSingleton<EventThumbs>(thumbs)
    ..registerSingleton<HubStore>(store)
    ..registerSingleton<HubCacheStore>(hubCache)
    ..registerSingleton<DeviceIdentity>(
      overrides.deviceIdentity ?? DeviceIdentity(secrets: secrets),
    )
    ..registerSingleton<HubSessions>(
      HubSessions(
        store: store,
        prefs: prefs,
        open: overrides.openHub ?? openReal,
        openDemo: overrides.openDemo ?? openDemo,
        cache: hubCache,
        thumbs: thumbs,
      ),
      dispose: (s) => s.dispose(),
    )
    ..registerSingleton<HubKeepAlive>(
      overrides.keepAlive ??
          (caps.hubKeepAliveService
              ? AndroidHubKeepAlive()
              : shell != null
              ? DesktopHubKeepAlive(
                  shell: shell,
                  prefs: prefs,
                  menu: trayMenu,
                  tcpPort: PhoneHubPorts.computer.api,
                  udpPort: PhoneHubPorts.computer.udp,
                  firewall: caps.isWindows,
                )
              : const NoHubKeepAlive()),
    )
    ..registerSingleton<PhoneHub>(
      overrides.phoneHub ??
          (caps.phoneHub
              // Offered only once its library loads (HubLibrary).
              ? NativePhoneHub(
                  prefs: prefs,
                  // Seals its camera passwords (ADR 0044).
                  key: PhoneHubKey(
                    vault: overrides.hubKeyVault ?? PhoneHubKey.platformVault(),
                  ),
                  keepAlive: getIt<HubKeepAlive>(),
                  // A computer: a hub's own ports and a folder of its own,
                  // never the standalone hub's (ADR 0109).
                  ports: caps.desktop
                      ? PhoneHubPorts.computer
                      : PhoneHubPorts.phone,
                  dataDir: caps.desktop
                      ? () async =>
                            desktopHubDir(caps.os, Platform.environment) ??
                            '${(await getApplicationSupportDirectory()).path}/hub'
                      : null,
                  // Linux keeps its key in the Secret Service.
                  keyring: caps.isLinux
                      ? () =>
                            !getIt.isRegistered<KeyringStatus>() ||
                            getIt<KeyringStatus>().ok
                      : null,
                  cloudUrl: env.rendezvousUrl.isEmpty
                      ? null
                      : env.rendezvousUrl,
                )
              : const UnavailablePhoneHub()),
    )
    // A hub already running on this computer (ADR 0109).
    ..registerSingleton<LocalHubProbe>(
      overrides.localHub ?? LocalHubProbe(port: PhoneHubPorts.computer.api),
    )
    ..registerSingleton<LocalTimeZone>(
      overrides.timeZone ?? const LocalTimeZone(),
    )
    // The phone's network coming and going (ADR 0048).
    ..registerSingleton<NetworkWatch>(
      NetworkWatch(
        source:
            overrides.network ??
            (caps.networkWatch
                ? ConnectivityNetworkSource()
                : const StaticNetworkSource()),
      ),
      dispose: (w) => unawaited(w.dispose()),
    )
    ..registerSingleton<PresenceReporter>(
      PresenceReporter(
        sessions: getIt<HubSessions>(),
        prefs: prefs,
        geofencer:
            overrides.geofencer ?? (caps.geofences ? NativeGeofencer() : null),
      )..start(),
      dispose: (r) => r.dispose(),
    );

  // Haptics follow Settings → Appearance → Haptics.
  final themes = getIt<ThemeCubit>();
  haptics.enabled = themes.state.appearance.haptics;
  themes.stream.listen((s) => haptics.enabled = s.appearance.haptics);
}
