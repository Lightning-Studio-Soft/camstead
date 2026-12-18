import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_offline_sheet.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_pick.dart';
import 'package:camstead/features/history/presentation/screens/clip_player_screen.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:camstead/features/history/presentation/widgets/trim_sheet.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/onboarding/domain/setup_guide.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:camstead/features/recordings/presentation/cubit/recordings_cubit.dart';
import 'package:camstead/features/recordings/presentation/screens/recordings_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/activity_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/away_access_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/clip_storage_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/home_away_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/activity_screen.dart';
import 'package:camstead/features/settings/presentation/screens/appearance_screen.dart';
import 'package:camstead/features/settings/presentation/screens/away_access_screen.dart';
import 'package:camstead/features/settings/presentation/screens/clip_storage_screen.dart';
import 'package:camstead/features/settings/presentation/screens/home_away_screen.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:camstead/features/settings/presentation/widgets/rule_sheet.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:video_player/video_player.dart';

import '../helpers/fake_live.dart';
import '../helpers/fake_video.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

/// Cameras tab with a fixed state (no network, no timers).
class _SeededCameras extends CamerasCubit {
  _SeededCameras(HubRepository hub, CamerasState s)
    : super(hub: hub, cache: MemoryCameraCache(), clock: testClock) {
    emit(s);
  }
}

class _SeededGuide extends SetupGuideCubit {
  _SeededGuide(HubRepository hub, LocalPrefs prefs, SetupGuideState s)
    : super(
        hub: hub,
        prefs: prefs,
        permission: FakeAlertPermission(access: AlertAccess.on),
        setup: s.setup,
        clock: testClock,
        pairedAt: testNow,
        hubKept: () => false,
      ) {
    emit(s);
  }
}

class _SeededHistory extends HistoryCubit {
  _SeededHistory(super.hub, HistoryState s) {
    emit(s);
  }
}

class _SeededPlayer extends ClipPlayerCubit {
  _SeededPlayer(HubRepository hub, ClipPlayerState s)
    : super(hub: hub, sharer: RecordingSharer(), clip: s.clip) {
    emit(s);
  }
}

/// The trim sheet as it sits over the player, with a ready video.
class _TrimHarness extends StatefulWidget {
  const _TrimHarness({
    required this.asset,
    required this.thumbnail,
    this.zones = const [],
  });
  final String asset;
  final Uint8List thumbnail;
  final List<MaskArea> zones;

  @override
  State<_TrimHarness> createState() => _TrimHarnessState();
}

class _TrimHarnessState extends State<_TrimHarness> {
  late final _video = VideoPlayerController.asset(widget.asset);
  var _ready = false;

  @override
  void initState() {
    super.initState();
    unawaited(
      _video.initialize().then((_) {
        if (mounted) setState(() => _ready = true);
      }),
    );
  }

  @override
  void dispose() {
    unawaited(_video.dispose());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Align(
          alignment: Alignment.bottomCenter,
          child: Material(
            color: t.colors.surfaceRaised,
            shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
            child: Padding(
              padding: const EdgeInsets.only(top: CsSpace.s24),
              child: CsSheet(
                title: context.l10n.historyTrimTitle,
                child: TrimSheet(
                  durationMs: 12000,
                  controller: _ready ? _video : null,
                  thumbnail: widget.thumbnail,
                  privacyZones: widget.zones,
                  initialStartMs: 2000,
                  initialEndMs: 9000,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _SeededRecordings extends RecordingsCubit {
  _SeededRecordings(super.hub, RecordingsState s)
    : super(cameraId: DemoHub.livingId, clock: testClock) {
    emit(s);
  }
}

/// A real hub (not the demo), reached through the owner's VPN.
class _VpnHub extends FakeHubRepository {
  _VpnHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isDemo => false;

  @override
  HubLink get link => HubLink.online;

  @override
  HubRoute get route => HubRoute.vpn;
}

class _SeededAway extends AwayAccessCubit {
  _SeededAway(super._hub, AwayAccessState s) {
    emit(s);
  }
}

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(super._hub, HubSettingsState s) {
    emit(s);
  }
}

class _SeededActivity extends ActivityCubit {
  _SeededActivity(super.hub, ActivityState s) {
    emit(s);
  }
}

class _SeededStorage extends ClipStorageCubit {
  _SeededStorage(super.hub, ClipStorageState s) {
    emit(s);
  }
}

/// The empty Cameras' scan, finished: two cameras found on the network.
class _ScanFound extends AddCameraCubit {
  _ScanFound(super._hub);

  @override
  Future<void> discover() async => showFound(const [
    DiscoveredDevice(
      host: '192.168.1.161',
      brand: 'reolink',
      brandName: 'Reolink',
      name: 'Gate',
      added: false,
    ),
    DiscoveredDevice(
      host: '192.168.1.162',
      brand: 'reolink',
      brandName: 'Reolink',
      model: 'RLC-510A',
      added: false,
    ),
  ]);
}

class _SeededHomeAway extends HomeAwayCubit {
  _SeededHomeAway(super.hub, HomeAwayState s)
    : super(
        reporter: GetIt.I<PresenceReporter>(),
        timeZone: () async => 'Europe/Lisbon',
      ) {
    emit(s);
  }
}

/// A sheet as it sits over a screen.
Widget _sheet(String title, Widget child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, child: child),
          ),
        ),
      ),
    );
  },
);

class _SeededLive extends LiveCubit {
  _SeededLive(HubRepository hub, LiveState s)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

void main() {
  late FakeHubRepository hub;
  // A second demo hub whose first kept clip's camera has privacy zones.
  late FakeHubRepository zonesHub;
  late LocalPrefs prefs;
  final themeCubits = <String, ThemeCubit>{};
  late HistoryFeed allFeed;
  late HistoryFeed savedFeed;
  late Storage storage;
  late HistoryFeed manualFeed;
  final cameras = DemoHub.cameras(testNow);
  final cameraNames = {for (final c in cameras) c.id: c};
  final snapshots = {
    for (final c in cameras.where((c) => c.isOnline))
      c.id: assetBytes(DemoHub.sceneAsset(c.id)),
  };

  Future<ThemeCubit> themesFor(String key, Appearance a) async =>
      themeCubits[key] ??= await themeCubit(prefs, a);

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    GetIt.I.registerFactoryParam<AddCameraCubit, HubRepository, void>(
      (h, _) => _ScanFound(h),
    );
    hub = fakeHub();
    await warmEventThumbs(hub);
    await themesFor('grid', const Appearance());
    await themesFor('large', const Appearance(grid: GridLayout.large));
    // History: two clips saved, one named, so the marks and a title show.
    final first = (await hub.clips(limit: 6)).valueOrNull!.clips;
    await hub.updateClip(
      first[1].id,
      const ClipPatch(kept: true, title: 'Package delivered'),
    );
    await hub.updateClip(first[3].id, const ClipPatch(kept: true));
    allFeed = HistoryFeed(
      clips: (await hub.clips(limit: 6)).valueOrNull!.clips,
      clipsNext: 'more',
      events: (await hub.events(limit: 16)).valueOrNull!.events,
      eventsNext: 'more',
    );
    savedFeed = HistoryFeed(
      clips: (await hub.clips(kept: true)).valueOrNull!.clips,
    );
    storage = (await hub.storage()).valueOrNull!;
    zonesHub = fakeHub();
    final zoned = savedFeed.clips.first.cameraId;
    final zones = (await zonesHub.hubZones(zoned)).valueOrNull!;
    await zonesHub.setHubZones(
      zoned,
      HubZonesPatch(revision: zones.revision, privacy: _zones),
    );
    // A manual recording, saved: labelled as one, not by a detection.
    hub.captureAfter = Duration.zero;
    final pressed = (await hub.startRecording(
      DemoHub.livingId,
      'sub',
    )).valueOrNull!.clip!;
    final recorded = (await hub.stopRecording(
      DemoHub.livingId,
      pressed.id,
    )).valueOrNull!.clip!;
    manualFeed = HistoryFeed(
      clips: [
        recorded.copyWith(durationMs: 9400, sizeBytes: 593966),
        ...savedFeed.clips,
      ],
    );
    await warmClipThumbs(hub, {...allFeed.clips, ...savedFeed.clips, recorded});
    // Videos open at once and draw nothing: the poster shows through.
    FakeVideoPlatform.install();
  });
  tearDownAll(GetIt.I.reset);

  CamerasState camerasState() => CamerasState(
    status: CamerasStatus.ready,
    hub: DemoHub.hub(testNow, cameraCount: 4),
    cameras: cameras,
    snapshots: snapshots,
    snapshotAt: {for (final id in snapshots.keys) id: testNow},
    mode: ModeState(
      mode: HubMode.home,
      since: testNow,
      changedBy: 'This phone',
    ),
    // "Front Door only" at Home, "3 cameras" in Away.
    alerts: NotificationSettings(
      cameras: {
        for (final c in cameras)
          c.id: AlertKinds.defaults(c.capabilities.detections),
      },
    ),
    link: HubLink.online,
  );

  screenGolden(
    'welcome',
    (spec, scale) => phone(spec: spec, scale: scale, const WelcomeScreen()),
  );

  for (final layout in ['grid', 'large']) {
    screenGolden(
      'cameras $layout',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<ThemeCubit>.value(value: themeCubits[layout]!),
          BlocProvider<CamerasCubit>(
            create: (_) => _SeededCameras(hub, camerasState()),
          ),
        ],
        const CamerasView(),
      ),
    );
  }

  screenGolden(
    'camera view connecting',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            hub,
            LiveState(
              cameraId: DemoHub.livingId,
              camera: cameras.first,
              placeholder: snapshots[DemoHub.livingId],
              events: DemoHub.events(testNow)
                  .where((e) => e.cameraId == DemoHub.livingId)
                  .take(6)
                  .toList(),
            ),
          ),
        ),
      ],
      CameraView(hub: hub),
    ),
    // The connecting shimmer never settles.
    pump: precacheThenPump(8),
  );

  // The joystick and presets behind the Controls tile (2026-12-04: the camera
  // page like Tapo's).
  screenGolden(
    'camera view controls',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1200),
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            hub,
            LiveState(
              cameraId: DemoHub.livingId,
              camera: cameras.first,
              placeholder: snapshots[DemoHub.livingId],
            ),
          ),
        ),
      ],
      CameraView(hub: hub),
    ),
    pump: (tester) async {
      await precacheThenPump(8)(tester);
      // Opened at 1x; the 2x row stays closed (its tile is below the
      // surface the test can tap), showing large text's one tile a row.
      final tiles = find.byKey(const Key('live.tile.controls'));
      for (var i = 0; i < tiles.evaluate().length; i++) {
        await tester.tap(tiles.at(i), warnIfMissed: false);
      }
      await precacheThenPump(8)(tester);
    },
  );

  // An offline camera's tile, tapped (finding 11).
  screenGolden(
    'camera offline',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 520),
      Builder(
        builder: (context) => Align(
          alignment: Alignment.bottomCenter,
          child: Material(
            color: context.cs.colors.surfaceRaised,
            child: CsSheet(
              title: context.l10n.camerasOfflineTitle,
              child: CameraOfflineSheet(
                hub: hub,
                camera: cameras.firstWhere(
                  (c) => c.status == CameraStatus.offline,
                ),
              ),
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'camera view privacy',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            hub,
            LiveState(
              cameraId: DemoHub.livingId,
              camera: cameras.first.copyWith(status: CameraStatus.privacy),
              // Never shown while the camera sleeps.
              placeholder: snapshots[DemoHub.livingId],
              phase: LivePhase.closed,
              events: DemoHub.events(testNow)
                  .where((e) => e.cameraId == DemoHub.livingId)
                  .take(6)
                  .toList(),
            ),
          ),
        ),
      ],
      CameraView(hub: hub),
    ),
    pump: precacheThenPump(8),
  );

  screenGolden(
    'camera view floodlight',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            hub,
            LiveState(
              cameraId: DemoHub.yardId,
              camera: cameraNames[DemoHub.yardId],
              placeholder: snapshots[DemoHub.yardId],
              light: const LightState(on: true, brightness: 80),
            ),
          ),
        ),
      ],
      CameraView(hub: hub),
    ),
    pump: precacheThenPump(8),
  );

  // Record pressed: "Starting…" until the hub writes the camera's next
  // keyframe (the button cancels), then the time from that frame.
  for (final capturing in [false, true]) {
    screenGolden(
      'camera view recording ${capturing ? 'capturing' : 'starting'}',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1100),
        providers: [
          BlocProvider<LiveCubit>(
            create: (_) => _SeededLive(
              hub,
              LiveState(
                cameraId: DemoHub.livingId,
                camera: cameras.first,
                placeholder: snapshots[DemoHub.livingId],
                recording: ManualRecording(
                  clip: HubClip(
                    id: '0192a8f0-0000-7000-8000-0000000cd001',
                    cameraId: DemoHub.livingId,
                    startedAt: testNow.subtract(const Duration(seconds: 7)),
                    durationMs: capturing ? 6000 : 0,
                    sizeBytes: capturing ? 410000 : 0,
                    kept: true,
                    recording: true,
                    capturing: capturing,
                    manual: true,
                  ),
                  canStop: true,
                ),
                recordElapsed: capturing ? 7 : 0,
              ),
            ),
          ),
        ],
        CameraView(hub: hub),
      ),
      // The connecting shimmer and the spinner never settle.
      pump: precacheThenPump(8),
    );
  }

  // Phone only after the phone's key was lost (ADR 0044): two cameras wait
  // for their passwords.
  screenGolden('cameras passwords needed', (spec, scale) {
    final s = camerasState();
    final lost = {DemoHub.doorId, DemoHub.yardId};
    return phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!),
        BlocProvider<CamerasCubit>(
          create: (_) => _SeededCameras(
            hub,
            CamerasState(
              status: s.status,
              hub: s.hub,
              cameras: [
                for (final c in s.cameras)
                  if (lost.contains(c.id))
                    c.copyWith(
                      status: CameraStatus.authFailed,
                      needsPassword: true,
                    )
                  else
                    c,
              ],
              snapshots: {...s.snapshots}
                ..removeWhere((id, _) => lost.contains(id)),
              snapshotAt: {...s.snapshotAt}
                ..removeWhere((id, _) => lost.contains(id)),
              mode: s.mode,
              link: s.link,
            ),
          ),
        ),
      ],
      const CamerasView(),
    );
  });

  // Two RTSPS cameras behind one server show a new certificate (ADR 0055):
  // their pictures say so, and the owner is asked.
  screenGolden('cameras certificate changed', (spec, scale) {
    final s = camerasState();
    final changed = {DemoHub.doorId, DemoHub.yardId};
    return phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!),
        BlocProvider<CamerasCubit>(
          create: (_) => _SeededCameras(
            hub,
            CamerasState(
              status: s.status,
              hub: s.hub,
              cameras: [
                for (final c in s.cameras)
                  if (changed.contains(c.id))
                    c.copyWith(
                      status: CameraStatus.offline,
                      certificateChanged: CertificateChange(
                        pinned: 'ab' * 32,
                        offered: 'cd' * 32,
                      ),
                    )
                  else
                    c,
              ],
              snapshots: {...s.snapshots}
                ..removeWhere((id, _) => changed.contains(id)),
              snapshotAt: {...s.snapshotAt}
                ..removeWhere((id, _) => changed.contains(id)),
              mode: s.mode,
              link: s.link,
            ),
          ),
        ),
      ],
      const CamerasView(),
    );
  });

  // The first days (2026-12-04): "Finish setting up" with the first
  // step ticked, and the status line saying alerts are off.
  screenGolden('cameras setup guide', (spec, scale) {
    final s = camerasState();
    return phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!),
        BlocProvider<CamerasCubit>(create: (_) => _SeededCameras(hub, s)),
        BlocProvider<SetupGuideCubit>(
          create: (_) => _SeededGuide(
            hub,
            prefs,
            const SetupGuideState(
              setup: GuideSetup.owner,
              loaded: true,
              facts: GuideFacts(cameras: 4, access: AlertAccess.on),
            ),
          ),
        ),
      ],
      const CamerasView(),
    );
  });

  screenGolden('cameras privacy', (spec, scale) {
    final s = camerasState();
    return phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!),
        BlocProvider<CamerasCubit>(
          create: (_) => _SeededCameras(
            hub,
            CamerasState(
              status: s.status,
              hub: s.hub,
              cameras: [
                for (final c in s.cameras)
                  if (c.id == DemoHub.livingId)
                    c.copyWith(status: CameraStatus.privacy)
                  else
                    c,
              ],
              snapshots: {...s.snapshots}..remove(DemoHub.livingId),
              snapshotAt: {...s.snapshotAt}..remove(DemoHub.livingId),
              mode: s.mode,
              link: s.link,
            ),
          ),
        ),
      ],
      const CamerasView(),
    );
  });

  // A new home: the scan runs in place and shows what it found (finding 6).
  screenGolden('cameras empty', (spec, scale) {
    final s = camerasState();
    return phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!),
        BlocProvider<CamerasCubit>(
          create: (_) => _SeededCameras(
            hub,
            CamerasState(
              status: s.status,
              hub: DemoHub.hub(testNow, cameraCount: 0),
              mode: s.mode,
              link: s.link,
            ),
          ),
        ),
      ],
      const CamerasView(),
    );
  }, pump: precacheThenPump(8));

  for (final mode in [HistoryMode.all, HistoryMode.saved]) {
    screenGolden(
      'history ${mode.name}',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<HistoryCubit>(
            create: (_) => _SeededHistory(
              hub,
              HistoryState(
                status: HistoryStatus.ready,
                mode: mode,
                cameras: cameraNames,
                feed: mode == HistoryMode.all ? allFeed : savedFeed,
                storage: mode == HistoryMode.saved ? storage : null,
              ),
            ),
          ),
        ],
        HistoryView(hub: hub),
      ),
      // A recording chip pulses forever.
      pump: precacheThenPump(16),
    );
  }

  screenGolden(
    'history saved manual recording',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<HistoryCubit>(
          create: (_) => _SeededHistory(
            hub,
            HistoryState(
              status: HistoryStatus.ready,
              mode: HistoryMode.saved,
              cameras: cameraNames,
              feed: manualFeed,
              storage: storage,
            ),
          ),
        ),
      ],
      HistoryView(hub: hub),
    ),
    pump: precacheThenPump(16),
  );

  screenGolden('clip player', (spec, scale) {
    final clip = savedFeed.clips.first;
    return phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<ClipPlayerCubit>(
          create: (_) => _SeededPlayer(
            hub,
            ClipPlayerState(
              clip: clip,
              load: ClipLoad.ready,
              progress: 1,
              source: ClipAsset(
                DemoHub.clipAsset(clip.cameraId, clip.kinds.first)!,
              ),
            ),
          ),
        ),
      ],
      ClipPlayerView(
        hub: hub,
        cameraName: cameraNames[clip.cameraId]?.name,
        autoplay: false,
      ),
    );
  }, pump: precacheThenPump(8));

  // The clip still holds the privacy zones: the player and its trim
  // sheet cover them (ADR 0112, 2026-12-05).
  screenGolden('clip player zones', (spec, scale) {
    final clip = savedFeed.clips.first;
    return phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<ClipPlayerCubit>(
          create: (_) => _SeededPlayer(
            zonesHub,
            ClipPlayerState(
              clip: clip,
              load: ClipLoad.ready,
              progress: 1,
              source: ClipAsset(
                DemoHub.clipAsset(clip.cameraId, clip.kinds.first)!,
              ),
            ),
          ),
        ),
      ],
      ClipPlayerView(
        hub: zonesHub,
        cameraName: cameraNames[clip.cameraId]?.name,
        autoplay: false,
      ),
    );
  }, pump: precacheThenPump(8));

  screenGolden('trim sheet zones', (spec, scale) {
    final clip = savedFeed.clips.first;
    return phone(
      spec: spec,
      scale: scale,
      _TrimHarness(
        asset: DemoHub.clipAsset(clip.cameraId, clip.kinds.first)!,
        thumbnail: assetBytes(
          DemoHub.eventAsset(clip.cameraId, clip.kinds.first),
        ),
        zones: _zones.areas,
      ),
    );
  }, pump: precacheThenPump(8));

  screenGolden('trim sheet', (spec, scale) {
    final clip = savedFeed.clips.first;
    return phone(
      spec: spec,
      scale: scale,
      _TrimHarness(
        asset: DemoHub.clipAsset(clip.cameraId, clip.kinds.first)!,
        thumbnail: assetBytes(
          DemoHub.eventAsset(clip.cameraId, clip.kinds.first),
        ),
      ),
    );
  }, pump: precacheThenPump(8));

  screenGolden(
    'appearance',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1400),
      providers: [BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!)],
      const AppearanceScreen(),
    ),
  );

  screenGolden(
    'home away',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<HomeAwayCubit>(
          create: (_) => _SeededHomeAway(
            hub,
            HomeAwayState(
              loading: false,
              automation: DemoHub.automation,
              mode: ModeState(
                mode: HubMode.away,
                since: testNow.subtract(const Duration(minutes: 12)),
                changedBy: 'Everyone left',
              ),
              devices: [
                for (final d in DemoHub.devices(testNow))
                  if (d.current)
                    Device(
                      id: d.id,
                      name: d.name,
                      platform: d.platform,
                      role: d.role,
                      pairedAt: d.pairedAt,
                      current: true,
                      presence: DevicePresence(
                        home: false,
                        at: testNow.subtract(const Duration(minutes: 12)),
                      ),
                    )
                  else
                    d,
              ],
              sharing: true,
              location: true,
              phoneTimeZone: 'Europe/Lisbon',
            ),
          ),
        ),
      ],
      const HomeAwayView(),
    ),
  );

  final yesterday = DateTime(2026, 10, 3);
  final dayRecordings = DemoHub.recordings(
    DemoHub.livingId,
    yesterday,
    testNow,
  ).reversed.toList();
  screenGolden(
    'recordings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1400),
      providers: [
        BlocProvider<RecordingsCubit>(
          create: (_) => _SeededRecordings(
            hub,
            RecordingsState(
              loading: false,
              days: [for (var d = 4; d >= 1; d--) DateTime(2026, 10, d)],
              day: yesterday,
              recordings: dayRecordings,
              selected: dayRecordings[3],
              progress: 0.6,
            ),
          ),
        ),
      ],
      const RecordingsView(cameraName: 'Living Room'),
    ),
    pump: precacheThenPump(6),
  );

  screenGolden(
    'activity',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<ActivityCubit>(
          create: (_) => _SeededActivity(
            hub,
            ActivityState(loading: false, entries: DemoHub.audit(testNow)),
          ),
        ),
      ],
      const ActivityView(),
    ),
  );

  screenGolden(
    'away setup',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 760),
      providers: [
        BlocProvider<AwayAccessCubit>(
          create: (_) => _SeededAway(
            hub,
            const AwayAccessState(
              loading: false,
              settings: CloudSettings(
                mode: CloudMode.off,
                chosen: false,
                locked: false,
                status: CloudStatus.off,
              ),
            ),
          ),
        ),
      ],
      const AwayAccessView(setup: true),
    ),
  );

  final vpnHub = _VpnHub();
  final awayInfo = DemoHub.hub(testNow, cameraCount: 4);
  screenGolden(
    'hub settings vpn',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<HubSettingsCubit>(
          create: (_) => _SeededHubSettings(
            vpnHub,
            HubSettingsState(
              loading: false,
              route: HubRoute.vpn,
              hub: HubInfo(
                id: awayInfo.id,
                name: awayInfo.name,
                version: awayInfo.version,
                time: awayInfo.time,
                cameraCount: awayInfo.cameraCount,
                mode: awayInfo.mode,
                publicKey: awayInfo.publicKey,
                lanAddresses: const ['192.168.1.76:8443'],
                vpnAddresses: const ['100.101.102.103:8443'],
                helperUrl: 'https://helper.example.net',
              ),
              devices: DemoHub.devices(testNow),
              groups: DemoHub.groups(),
            ),
          ),
        ),
      ],
      const HubSettingsView(),
    ),
  );

  final folder = DemoHub.storageTarget(testNow);
  screenGolden(
    'clip storage',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1300),
      providers: [
        BlocProvider<ClipStorageCubit>(
          create: (_) => _SeededStorage(
            hub,
            ClipStorageState(
              loading: false,
              saved: folder,
              draft: folder,
              disk: const Storage(
                clipCount: 412,
                clipBytes: 18600000000,
                keptCount: 9,
                keptBytes: 410000000,
                retentionDays: 30,
                diskFreeBytes: 9200000000,
                diskTotalBytes: 250000000000,
                recordingPaused: true,
              ),
            ),
          ),
        ),
      ],
      const ClipStorageView(),
    ),
  );

  final bucket = StorageTarget(
    target: const BucketTarget(
      endpoint: 'https://s3.eu-west-1.amazonaws.com',
      region: 'eu-west-1',
      bucket: 'family-clips',
      prefix: 'home',
      accessKeyId: 'AKIAEXAMPLE',
      hasSecret: true,
    ),
    retentionDays: 90,
    hubDays: 0,
    status: TargetStatus(
      pending: 4,
      copied: 312,
      lastCopyAt: testNow.subtract(const Duration(hours: 3)),
      lastError: 'Generic S3 error: request timed out',
    ),
  );
  screenGolden(
    'clip storage bucket',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1500),
      providers: [
        BlocProvider<ClipStorageCubit>(
          create: (_) => _SeededStorage(
            hub,
            ClipStorageState(loading: false, saved: bucket, draft: bucket),
          ),
        ),
      ],
      const ClipStorageView(),
    ),
  );

  screenGolden(
    'rule sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      Builder(
        builder: (context) => _sheet(
          context.l10n.settingsHomeAwayEditRule,
          RuleSheet(initial: DemoHub.automation.schedule.last, canDelete: true),
        ),
      ),
    ),
  );

  screenGolden(
    'theme gallery',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1200),
      providers: [BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!)],
      const ThemeGalleryScreen(),
    ),
  );

  // ---- Tablets and desktops (ADR 0108): the tabs' rail, two panes.

  wideGolden(
    'welcome',
    (w) =>
        wide(spec: w.spec, scale: w.scale, size: w.size, const WelcomeScreen()),
  );

  final ringPicture = File('assets/demo/door_person.png').readAsBytesSync();

  /// The Cameras tab, with [open] live beside the list.
  Widget camerasPanes(WideScenario w, {String? open, bool ring = false}) =>
      wide(
        spec: w.spec,
        scale: w.scale,
        size: w.size,
        tab: 0,
        providers: [
          BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!),
          BlocProvider<CamerasCubit>(
            create: (_) => _SeededCameras(hub, camerasState()),
          ),
          BlocProvider<CsSelection<String>>(
            create: (_) => CsSelection<String>(open),
          ),
        ],
        CamerasPanes(
          live: (id, camera, picture) => BlocProvider<LiveCubit>(
            create: (_) => _SeededLive(
              hub,
              LiveState(
                cameraId: id,
                camera: camera,
                placeholder: ring ? ringPicture : picture,
                ringing: ring,
                events: DemoHub.events(testNow)
                    .where((e) => e.cameraId == id)
                    .take(6)
                    .toList(),
              ),
            ),
            child: CameraView(hub: hub),
          ),
        ),
      );

  // Nothing picked: a wide window opens the first online camera itself.
  wideGolden(
    'cameras',
    camerasPanes,
    // The camera opens after the first frame: its pictures load then.
    pump: (tester) async {
      await tester.pump();
      await precacheThenPump(8)(tester);
    },
  );
  wideGolden(
    'cameras live',
    (w) => camerasPanes(w, open: DemoHub.doorId),
    // The connecting shimmer never settles.
    pump: precacheThenPump(8),
  );

  // A ring tapped while the list is on top and the door open beside it
  // (2026-12-17): Talk and Dismiss over the pane, no second page.
  wideGolden(
    'cameras ring',
    (w) => camerasPanes(w, open: DemoHub.doorId, ring: true),
    pump: precacheThenPump(8),
  );

  wideGolden('history', (w) {
    final clip = savedFeed.clips.first;
    return wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      tab: 1,
      providers: [
        BlocProvider<HistoryCubit>(
          create: (_) => _SeededHistory(
            hub,
            HistoryState(
              status: HistoryStatus.ready,
              cameras: cameraNames,
              feed: allFeed,
            ),
          ),
        ),
        BlocProvider<HistoryPick>(
          create: (_) => HistoryPick()
            ..select(
              ClipRouteArgs(
                clip: clip,
                cameraName: cameraNames[clip.cameraId]?.name,
              ),
            ),
        ),
      ],
      HistoryPanes(
        hub: hub,
        player: (a) => BlocProvider<ClipPlayerCubit>(
          create: (_) => _SeededPlayer(
            hub,
            ClipPlayerState(
              clip: a.clip,
              load: ClipLoad.ready,
              progress: 1,
              source: ClipAsset(
                DemoHub.clipAsset(a.clip.cameraId, a.clip.kinds.first)!,
              ),
            ),
          ),
          child: ClipPlayerView(
            hub: hub,
            cameraName: a.cameraName,
            autoplay: false,
          ),
        ),
      ),
    );
  }, pump: precacheThenPump(16));

  /// The Settings tab with [open]'s page beside the list.
  Widget settingsPanes(WideScenario w, String open, Widget Function() page) =>
      wide(
        spec: w.spec,
        scale: w.scale,
        size: w.size,
        tab: 2,
        providers: [
          BlocProvider<ThemeCubit>.value(value: themeCubits['grid']!),
          BlocProvider<CsSelection<String>>(
            create: (_) => CsSelection<String>(open),
          ),
        ],
        SettingsPanes(pages: {open: page}),
      );

  wideGolden(
    'settings',
    (w) => settingsPanes(
      w,
      SettingsPaths.appearance,
      () => const AppearanceScreen(),
    ),
  );

  wideGolden(
    'hub settings',
    (w) => settingsPanes(
      w,
      SettingsPaths.hub,
      () => BlocProvider<HubSettingsCubit>(
        create: (_) => _SeededHubSettings(
          vpnHub,
          HubSettingsState(
            loading: false,
            route: HubRoute.vpn,
            hub: HubInfo(
              id: awayInfo.id,
              name: awayInfo.name,
              version: awayInfo.version,
              time: awayInfo.time,
              cameraCount: awayInfo.cameraCount,
              mode: awayInfo.mode,
              publicKey: awayInfo.publicKey,
              lanAddresses: const ['192.168.1.76:8443'],
              vpnAddresses: const ['100.101.102.103:8443'],
              helperUrl: 'https://helper.example.net',
            ),
            devices: DemoHub.devices(testNow),
            groups: DemoHub.groups(),
          ),
        ),
        child: const HubSettingsView(),
      ),
    ),
  );
}

/// Two privacy zones (ADR 0112) for the zone goldens.
const _zones = HubPrivacyZones(
  enabled: true,
  areas: [
    MaskArea(x: 0.05, y: 0.08, width: 0.3, height: 0.35),
    MaskArea(x: 0.62, y: 0.5, width: 0.3, height: 0.4),
  ],
);
