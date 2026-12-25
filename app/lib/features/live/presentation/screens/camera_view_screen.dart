import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/lock/app_unlocked.dart';
import 'package:camstead/core/platform/system_settings.dart';
import 'package:camstead/core/push/alert_routes.dart' show RingSpot;
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/widgets/event_picture.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_summary_cubit.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_offer.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/camera_cloud_cubit.dart';
import 'package:camstead/features/doorbell/data/ring_pages.dart';
import 'package:camstead/features/doorbell/data/ring_pictures.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/live_layout.dart';
import 'package:camstead/features/live/presentation/widgets/camera_tiles.dart';
import 'package:camstead/features/live/presentation/widgets/cloud_video.dart';
import 'package:camstead/features/live/presentation/widgets/live_keys.dart';
import 'package:camstead/features/live/presentation/widgets/privacy_zones_overlay.dart';
import 'package:camstead/features/live/presentation/widgets/snapshot_sheet.dart';
import 'package:camstead/features/live/presentation/widgets/zoomable_video.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/screens/get_more_sheet.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart' show DateFormat;

/// Arguments the camera view's cubit is built with.
class LiveArgs {
  const LiveArgs({
    required this.hub,
    required this.cameraId,
    this.camera,
    this.placeholder,
  });
  final HubRepository hub;
  final String cameraId;
  final Camera? camera;
  final Uint8List? placeholder;
}

class CameraViewScreen extends StatelessWidget {
  const CameraViewScreen({
    required this.cameraId,
    this.camera,
    this.placeholder,
    this.answer = false,
    this.ring = false,
    super.key,
  });

  final String cameraId;
  final Camera? camera;
  final Uint8List? placeholder;

  /// Answering a doorbell ring: talk starts with the video (ADR 0023).
  final bool answer;

  /// A tap on a ring's alert: the video first, Talk and Dismiss over it
  /// (ADR 0023, 2026-12-17).
  final bool ring;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (context) {
        final cubit = GetIt.I<LiveCubit>(
          param1: LiveArgs(
            hub: hub,
            cameraId: cameraId,
            camera: camera,
            placeholder: placeholder,
          ),
        );
        unawaited(cubit.start());
        if (answer || ring) _ring(cubit, cameraId, talk: answer);
        // A ring tapped later, with this page showing, comes here (not a
        // second page). The router says which shows ([RingSpot]), so a pane
        // under a page, or a page under another, takes none.
        if (GetIt.I.isRegistered<RingPages>()) {
          final remove = GetIt.I<RingPages>().add(
            cameraId,
            ({required talk}) =>
                _ring(cubit, cameraId, talk: talk, again: true),
            spot: context.getInheritedWidgetOfExactType<CsPane>() == null
                ? RingSpot.page
                : RingSpot.pane,
          );
          cubit.stream.listen(null, onDone: remove);
        }
        return cubit;
      },
      child: CameraView(hub: hub),
    ),
  );

  /// A ring tapped for this camera: Talk and Dismiss over the door, or
  /// [talk] (the alert's Answer) at once, and the ring's picture from its
  /// alert while the video connects. [again]: this page was open already.
  static void _ring(
    LiveCubit cubit,
    String cameraId, {
    required bool talk,
    bool again = false,
  }) {
    if (talk) {
      unawaited(_answerWhenUnlocked(cubit));
    } else {
      cubit.ring();
    }
    // The ring's picture from its alert, at once (no hub needed).
    final picture = GetIt.I.isRegistered<RingPictures>()
        ? GetIt.I<RingPictures>().take(cameraId)
        : null;
    unawaited(
      picture?.then((jpeg) {
        if (jpeg != null) cubit.ringPicture(jpeg, again: again);
      }),
    );
  }

  /// Never a microphone behind App lock: talk waits for the unlock.
  static Future<void> answerWhenUnlocked(LiveCubit cubit) =>
      _answerWhenUnlocked(cubit);

  static Future<void> _answerWhenUnlocked(LiveCubit cubit) async {
    if (GetIt.I.isRegistered<AppUnlocked>()) {
      await GetIt.I<AppUnlocked>().wait();
    }
    cubit.answer();
  }
}

class CameraView extends StatefulWidget {
  const CameraView({required this.hub, super.key});
  final HubRepository hub;

  @override
  State<CameraView> createState() => _CameraViewState();
}

class _CameraViewState extends State<CameraView> with WidgetsBindingObserver {
  var _fullscreen = false;
  final _system = CsFullScreen();

  /// Beside a list (two panes, ADR 0108), not a page of its own.
  bool get _inPane => CsPane.maybeOf(context) != null;

  /// In a pane: its tab is on screen and nothing covers it.
  var _shown = true;

  /// What the camera does, for the tiles under the video (owners and
  /// admins).
  late final _summary = CameraSummaryCubit(widget.hub);
  var _summaryAsked = false;

  /// What its cloud recording and this phone's alerts say, for their tiles:
  /// the cloud for the owner only, the alerts for every role. Null where
  /// this build has none (a test, no account).
  late final CameraCloudCubit? _cloud =
      cloudRecordingForHub(widget.hub) &&
          GetIt.I.isRegistered<CameraCloudCubit>()
      ? GetIt.I<CameraCloudCubit>(
          param1: widget.hub,
          param2: context.read<LiveCubit>().state.cameraId,
        )
      : null;
  late final AlertsCubit? _alerts = GetIt.I.isRegistered<AlertsCubit>()
      ? GetIt.I<AlertsCubit>(param1: widget.hub)
      : null;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _askSummary(context.read<LiveCubit>().state);
  }

  /// Reads the tiles' values once the camera is known: the hub's settings
  /// for owners and admins, its cloud for the owner, alerts for anyone.
  void _askSummary(LiveState s) {
    final camera = s.camera;
    if (_summaryAsked || camera == null) return;
    _summaryAsked = true;
    if (context.read<LiveCubit>().manages) unawaited(_summary.load(camera));
    if (_cloud != null && cloudRecordingForCamera(widget.hub, camera)) {
      unawaited(_cloud.load(camera));
    }
    unawaited(_alerts?.load(pictures: false));
  }

  /// A camera just added, playing for the first time: a small "Backyard
  /// is live" (2026-12-04: that small, no celebration).
  void _firstLive(BuildContext context, LiveState s) {
    final name = s.camera?.name;
    if (name == null || !GetIt.I.isRegistered<LocalPrefs>()) return;
    final prefs = GetIt.I<LocalPrefs>();
    final key = LocalPrefs.liveNew(
      context.read<LiveCubit>().hub.hubId,
      s.cameraId,
    );
    if (prefs.getBool(key) != true) return;
    unawaited(prefs.remove(key));
    CsToast.show(
      context,
      context.l10n.liveIsLive(name),
      kind: CsToastKind.success,
      icon: CsIconsFill.videoCamera,
    );
  }

  /// A page covers this one, or another tab.
  var _covered = false;

  /// Back from any page (the bell, the gear, All settings, a tile's, an
  /// alert's): what the tiles say may have changed there.
  void _readTilesAgain() {
    final camera = context.read<LiveCubit>().state.camera;
    if (!_summaryAsked || camera == null) return;
    unawaited(
      readTilesAgain(
        hub: widget.hub,
        camera: camera,
        summary: _summary,
        cloud: _cloud,
        alerts: _alerts,
      ),
    );
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final covered = !TickerMode.valuesOf(context).enabled;
    if (covered != _covered) {
      _covered = covered;
      if (!covered) _readTilesAgain();
    }
    // In a pane the video stops while another tab or a page covers it, and
    // starts again when it shows (a page pushed over it stops it too).
    final shown = TickerMode.valuesOf(context).enabled;
    if (_inPane && shown != _shown) {
      _shown = shown;
      final cubit = context.read<LiveCubit>();
      if (shown) {
        cubit.resume();
      } else {
        unawaited(cubit.pause());
      }
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    unawaited(_summary.close());
    unawaited(_cloud?.close());
    unawaited(_alerts?.close());
    unawaited(_system.leave());
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState s) {
    if (s != AppLifecycleState.resumed &&
        context.read<LiveCubit>().state.talking) {
      unawaited(context.read<LiveCubit>().stopTalk());
    }
    final cubit = context.read<LiveCubit>();
    if (s == AppLifecycleState.paused || s == AppLifecycleState.hidden) {
      unawaited(cubit.pause());
    } else if (s == AppLifecycleState.resumed && _shown) {
      cubit.resume();
    }
    // Alerts may have been allowed in the phone's settings meanwhile, or
    // snoozed from one.
    if (s == AppLifecycleState.resumed && _summaryAsked) {
      unawaited(_alerts?.load(pictures: false));
    }
  }

  /// True full screen: the video alone, the system bars hidden. A phone
  /// also turns to landscape; a tablet or a desktop window keeps its
  /// orientation (ADR 0108). Beside a list, the video leaves the pane for
  /// the whole window.
  Future<void> _toggleFullscreen() async {
    if (_inPane) {
      if (!_fullscreen) await _fullscreenFromPane();
      return;
    }
    setState(() => _fullscreen = !_fullscreen);
    await (_fullscreen ? _system.enter(context) : _system.leave());
  }

  /// The pane's video over the whole window, on the same session: a route
  /// that lets the pane under it keep playing (not opaque).
  Future<void> _fullscreenFromPane() async {
    final cubit = context.read<LiveCubit>();
    setState(() => _fullscreen = true);
    unawaited(_system.enter(context, turn: false));
    await Navigator.of(context, rootNavigator: true).push(
      PageRouteBuilder<void>(
        opaque: false,
        transitionDuration: CsMotion.of(context, CsMotion.base),
        reverseTransitionDuration: CsMotion.of(context, CsMotion.fast),
        pageBuilder: (context, _, _) => BlocProvider.value(
          value: cubit,
          child: _FullscreenPage(hub: widget.hub),
        ),
        transitionsBuilder: (context, a, _, child) =>
            FadeTransition(opacity: a, child: child),
      ),
    );
    await _system.leave();
    if (mounted) setState(() => _fullscreen = false);
  }

  void _onEffect(BuildContext context, LiveState s) {
    final l = context.l10n;
    switch (s.effect) {
      case LiveEffect.sirenOn:
        CsToast.show(
          context,
          l.liveSirenOn,
          kind: CsToastKind.warning,
          icon: CsIconsFill.siren,
          actionLabel: l.liveSirenStop,
          actionKey: const Key('live.sirenStop'),
          onAction: () => unawaited(context.read<LiveCubit>().sirenOff()),
        );
      case LiveEffect.sirenOff:
        CsToast.show(context, l.liveSirenOff, kind: CsToastKind.success);
      case LiveEffect.relayWarning:
        CsToast.show(context, l.liveRelayWarning, kind: CsToastKind.warning);
      case LiveEffect.relayHd:
        CsToast.show(context, l.liveRelayHd);
      case LiveEffect.hdFailed:
        CsToast.show(context, l.liveHdFailed, kind: CsToastKind.warning);
      case LiveEffect.answerNoTalk:
        CsToast.show(context, l.liveAnswerNoTalk);
      // The microphone was refused: say so, with the way to allow it.
      case LiveEffect.talkFailed when s.failure?.code == 'microphone_denied':
        CsToast.show(
          context,
          failureText(l, s.failure),
          kind: CsToastKind.warning,
          actionLabel: canOpenSystemSettings(SettingsPage.microphone)
              ? l.liveMicSettings
              : null,
          actionKey: const Key('live.micSettings'),
          onAction: () =>
              unawaited(openSystemSettings(SettingsPage.microphone)),
        );
      case LiveEffect.snapshotFailed ||
          LiveEffect.sirenFailed ||
          LiveEffect.talkFailed ||
          LiveEffect.recordFailed ||
          LiveEffect.privacyFailed ||
          LiveEffect.lightFailed ||
          LiveEffect.cloudVideoFailed:
        showFailure(context, s.failure);
      // A Ring camera, opened for the first time (ADR 0061): ask once.
      case LiveEffect.askCloudVideo:
        final cubit = context.read<LiveCubit>();
        unawaited(() async {
          final on = await showCloudVideoSheet(
            context,
            maker: s.camera?.cloudMaker ?? '',
          );
          if (on != null) await cubit.setCloudVideo(on: on);
        }());
      // A still: the sheet with Download and Share (2026-10-17).
      case LiveEffect.snapshotReady:
        if (s.snapshot case final jpeg?) {
          final cubit = context.read<LiveCubit>();
          unawaited(
            showSnapshotSheet(
              context,
              jpeg: jpeg,
              onSave: () => cubit.saveSnapshot(jpeg),
              onShare: () => cubit.shareSnapshot(jpeg),
            ),
          );
        }
      case LiveEffect.recordingSaved:
        // Ended on its own: say why, it's saved all the same.
        final why = switch (s.recordStopReason) {
          RecordingStopReason.timeLimit => l.clipAudioStoppedTime(
            s.recording.limitSeconds ~/ 60,
          ),
          RecordingStopReason.sizeLimit => l.clipAudioStoppedSize,
          RecordingStopReason.diskFull =>
            !phoneOnlyActive()
                ? l.clipAudioStoppedDisk
                : onThisComputer()
                ? l.desktopClipStoppedDisk
                : l.clipAudioStoppedDiskPhone,
          RecordingStopReason.privacy => l.clipAudioStoppedPrivacy,
          // ---- media and storage (2026-10-17)
          RecordingStopReason.streamChanged => l.displayRecordingStopped,
          null => null,
        };
        CsToast.show(
          context,
          why ?? l.liveRecordingSaved,
          kind: why == null ? CsToastKind.success : CsToastKind.warning,
          actionLabel: l.liveOpenRecording,
          actionKey: const Key('live.openRecording'),
          onAction: () => unawaited(
            context.push(
              AppRoutes.clip(s.recording.clip!.id),
              extra: ClipRouteArgs(
                clip: s.recording.clip!,
                cameraName: s.camera?.name,
              ),
            ),
          ),
        );
      case null:
        break;
    }
  }

  @override
  Widget build(BuildContext context) => MultiBlocProvider(
    providers: [
      BlocProvider.value(value: _summary),
      if (_cloud case final cloud?) BlocProvider.value(value: cloud),
      if (_alerts case final alerts?) BlocProvider.value(value: alerts),
    ],
    child: MultiBlocListener(
      listeners: [
        BlocListener<LiveCubit, LiveState>(
          listenWhen: (a, b) => a.camera == null && b.camera != null,
          listener: (_, s) => _askSummary(s),
        ),
        BlocListener<LiveCubit, LiveState>(
          listenWhen: (a, b) =>
              a.phase != LivePhase.playing && b.phase == LivePhase.playing,
          listener: _firstLive,
        ),
        // A switch that went back by itself says why.
        if (_alerts case final alerts?)
          BlocListener<AlertsCubit, AlertsState>(
            bloc: alerts,
            listenWhen: (a, b) =>
                a.effectId != b.effectId && b.effect == AlertsEffect.failed,
            listener: (context, s) => showFailure(context, s.failure),
          ),
      ],
      child: _live(context),
    ),
  );

  Widget _live(BuildContext context) {
    final t = context.cs;
    return BlocConsumer<LiveCubit, LiveState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: _onEffect,
      builder: (context, s) {
        // In a pane the full screen is a route of its own; the pane stays.
        final full = _fullscreen && !_inPane;
        final stage = _VideoStage(
          state: s,
          hub: widget.hub,
          fullscreen: full,
          onFullscreen: () => unawaited(_toggleFullscreen()),
        );
        if (full) {
          return PopScope(
            canPop: false,
            onPopInvokedWithResult: (didPop, _) {
              if (!didPop) unawaited(_toggleFullscreen());
            },
            child: LiveKeys(
              fullscreen: true,
              onFullscreen: () => unawaited(_toggleFullscreen()),
              child: SideStripImmersive(
                child: Scaffold(
                  backgroundColor: t.colors.scrim,
                  // A ring tapped now: Talk and Dismiss over the video.
                  body: s.ringing
                      ? Stack(
                          children: [
                            Center(child: stage),
                            const Positioned(
                              left: 0,
                              right: 0,
                              bottom: 0,
                              child: _RingBar(fullscreen: true),
                            ),
                          ],
                        )
                      : Center(child: stage),
                ),
              ),
            ),
          );
        }
        return LiveKeys(
          onFullscreen: () => unawaited(_toggleFullscreen()),
          child: s.ringing && !_fullscreen
              ? Stack(
                  children: [
                    _page(context, s, stage),
                    const Positioned(
                      left: 0,
                      right: 0,
                      bottom: 0,
                      child: _RingBar(),
                    ),
                  ],
                )
              : _page(context, s, stage),
        );
      },
    );
  }

  /// A phone on its side (ADR 0122): the video as large as the height
  /// allows, its name and controls in a column beside it; without room for
  /// the column (the Duo closed, half of it open) the video takes the width.
  Widget _shortPage(LiveState s, Widget stage, double? column) => Scaffold(
    body: SafeArea(
      bottom: false,
      child: column == null
          ? CustomScrollView(
              slivers: [
                SliverToBoxAdapter(child: _TopBar(state: s)),
                // All of it with its buttons on the screen at once.
                SliverToBoxAdapter(
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: CsSpace.s12,
                    ),
                    child: ConstrainedBox(
                      constraints: BoxConstraints(
                        maxHeight: LiveLayout.shortVideo(
                          MediaQuery.sizeOf(context).height,
                          MediaQuery.paddingOf(context),
                        ),
                      ),
                      child: Center(child: stage),
                    ),
                  ),
                ),
                SliverPadding(
                  padding: const EdgeInsets.all(CsSpace.s12),
                  sliver: SliverList.list(
                    children: [
                      CameraTiles(state: s, ptz: true),
                      const SizedBox(height: CsSpace.s20),
                      _Controls(state: s, ptz: false),
                      _RecentEvents(state: s, hub: widget.hub),
                    ],
                  ),
                ),
              ],
            )
          : Row(
              children: [
                Expanded(
                  child: Padding(
                    padding: const EdgeInsetsDirectional.fromSTEB(
                      CsSpace.s12,
                      CsSpace.s12,
                      0,
                      CsSpace.s12,
                    ),
                    child: Center(child: stage),
                  ),
                ),
                SizedBox(
                  width: column,
                  child: Column(
                    children: [
                      _TopBar(state: s),
                      Expanded(
                        child: ListView(
                          key: const Key('live.controlsColumn'),
                          padding: const EdgeInsets.fromLTRB(
                            CsSpace.s12,
                            0,
                            CsSpace.s12,
                            CsSpace.s32,
                          ),
                          children: [
                            CameraTiles(state: s, ptz: true),
                            const SizedBox(height: CsSpace.s20),
                            _Controls(state: s, ptz: false),
                            _RecentEvents(state: s, hub: widget.hub),
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
    ),
  );

  Widget _page(BuildContext context, LiveState s, Widget stage) {
    if (CsLayout.windowSize(context).height < CsLayout.compactHeight) {
      final area = MediaQuery.sizeOf(context);
      return _shortPage(
        s,
        stage,
        LiveLayout.shortColumn(
          area.width - MediaQuery.paddingOf(context).horizontal,
        ),
      );
    }
    // A wide area: the controls in a column beside the video (ADR 0108).
    final side = LiveLayout.sideColumn(
      MediaQuery.sizeOf(context).width,
      bigText: MediaQuery.textScalerOf(context).scale(10) >= 20,
    );
    if (side != null) return _sidePage(context, s, stage, side);
    return Scaffold(
      body: SafeArea(
        bottom: false,
        child: CustomScrollView(
          slivers: [
            SliverToBoxAdapter(child: _TopBar(state: s)),
            SliverPadding(
              padding: CsLayout.inset(
                context,
                EdgeInsets.only(
                  left: SideStripScope.leftMargin(context, CsSpace.s12),
                  right: CsSpace.s12,
                ),
              ),
              sliver: SliverToBoxAdapter(child: stage),
            ),
            SliverPadding(
              padding: CsLayout.inset(
                context,
                const EdgeInsets.fromLTRB(
                  CsSpace.screen,
                  CsSpace.s20,
                  CsSpace.screen,
                  CsSpace.s32,
                ),
              ),
              sliver: SliverList.list(
                children: [
                  // What it does, and the joystick behind Controls.
                  CameraTiles(state: s, ptz: true),
                  const SizedBox(height: CsSpace.s20),
                  _Controls(state: s, ptz: false),
                  _RecentEvents(state: s, hub: widget.hub),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// The video and its recent events on the left, the controls in a
  /// column [column] wide on the right, each scrolling on its own.
  Widget _sidePage(
    BuildContext context,
    LiveState s,
    Widget stage,
    double column,
  ) => Scaffold(
    body: SafeArea(
      bottom: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _TopBar(state: s),
          Expanded(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: ListView(
                    key: const Key('live.videoColumn'),
                    padding: const EdgeInsetsDirectional.fromSTEB(
                      CsSpace.s12,
                      0,
                      0,
                      CsSpace.s32,
                    ),
                    children: [
                      stage,
                      // The joystick has the side column here.
                      Padding(
                        padding: const EdgeInsetsDirectional.only(
                          top: CsSpace.s20,
                        ),
                        child: CameraTiles(state: s, ptz: false),
                      ),
                      _RecentEvents(state: s, hub: widget.hub),
                    ],
                  ),
                ),
                SizedBox(
                  width: column + CsSpace.s20 + CsSpace.s12,
                  child: ListView(
                    key: const Key('live.controlsColumn'),
                    padding: const EdgeInsetsDirectional.fromSTEB(
                      CsSpace.s20,
                      0,
                      CsSpace.s12,
                      CsSpace.s32,
                    ),
                    children: [_Controls(state: s, ptz: true)],
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    ),
  );
}

/// A pane's live view over the whole window ([CameraView] beside a list):
/// the same session, the video alone. Close, Esc, F or Back return.
class _FullscreenPage extends StatelessWidget {
  const _FullscreenPage({required this.hub});
  final HubRepository hub;

  @override
  Widget build(BuildContext context) {
    void close() => Navigator.of(context).pop();
    return BlocBuilder<LiveCubit, LiveState>(
      builder: (context, s) => LiveKeys(
        fullscreen: true,
        onFullscreen: close,
        child: SideStripImmersive(
          child: Scaffold(
            backgroundColor: context.cs.colors.scrim,
            // Its picture doesn't fly from the list's tile.
            body: Stack(
              children: [
                HeroMode(
                  enabled: false,
                  child: Center(
                    child: _VideoStage(
                      state: s,
                      hub: hub,
                      fullscreen: true,
                      onFullscreen: close,
                    ),
                  ),
                ),
                // A ring tapped now: Talk and Dismiss over the video.
                if (s.ringing)
                  const Positioned(
                    left: 0,
                    right: 0,
                    bottom: 0,
                    child: _RingBar(fullscreen: true),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Why the video isn't there. In Phone only a camera that doesn't answer
/// is out of this phone's reach (the home's Wi-Fi), not "offline", and a
/// video that stopped because of it isn't the app failing to start
/// ("Reopen it" sent the owner the wrong way; ADR 0048).
String _videoFailure(AppLocalizations l, LiveState state) => state.cloudVideoOff
    ? l.cloudVideoOff(cloudMakerName(state.camera?.cloudMaker ?? 'ring'))
    : _outOfReach(state)
    ? l.networkOutOfReach
    : failureText(l, state.failure);

/// In Phone only, a camera this phone can't reach: watching it away from
/// home needs a hub, and the live view says so (2026-10-18).
bool _outOfReach(LiveState state) {
  final failure = state.failure;
  final status = state.camera?.status;
  final unreachable =
      failure?.kind == FailureKind.cameraOffline ||
      (failure?.kind == FailureKind.offline &&
          (status == CameraStatus.offline ||
              status == CameraStatus.connecting));
  return unreachable && phoneOnlyActive();
}

/// The page waits for the video: connecting, reopening, or for the camera
/// to answer. Not over a panel that says why there is none (privacy mode,
/// Ring's cloud off, a failure), and gone with the first frame.
bool _waitsForVideo(LiveState state) =>
    state.phase == LivePhase.connecting &&
    !state.private &&
    !state.cloudVideoOff;

/// The video froze and the page is opening it again: the last frame is
/// there, and the waiting pill says so (the title doesn't, and not twice).
bool _reconnects(LiveState state) =>
    state.phase == LivePhase.playing && state.stalled && !state.private;

class _TopBar extends StatelessWidget {
  const _TopBar({required this.state});
  final LiveState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final status = switch (state.phase) {
      _ when state.private => l.livePrivacyOn,
      // The pill over the video says it (and not twice).
      LivePhase.playing when _reconnects(state) => '',
      LivePhase.playing => state.hd ? l.liveStatusHd : l.liveStatusSd,
      LivePhase.failed => _videoFailure(l, state),
      _ when _waitsForVideo(state) => '',
      _ when context.read<LiveCubit>().away => l.liveConnectingAway,
      _ => l.liveConnecting,
    };
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        CsSpace.s4,
        CsSpace.s4,
        CsSpace.screen,
        CsSpace.s8,
      ),
      child: SideStripButtons(
        // Beside the list: close it (the video stops), not back.
        leading: CsPane.maybeOf(context) != null
            ? IconButton(
                key: const Key('live.close'),
                tooltip: l.commonClose,
                icon: const Icon(CsIcons.x),
                onPressed: () => closePage(context),
              )
            : IconButton(
                key: const Key('live.back'),
                tooltip: l.commonBack,
                icon: const Icon(CsIcons.arrowLeft),
                onPressed: () => context.pop(),
              ),
        actions: [
          // What it alerts this phone about.
          IconButton(
            key: const Key('live.alerts'),
            tooltip: l.alertsTitle,
            icon: const Icon(CsIcons.bell),
            onPressed: state.camera == null
                ? null
                : () => unawaited(
                    context.push(AlertsPaths.camera(state.cameraId)),
                  ),
          ),
          // The camera's settings: name, groups, its own settings, cloud.
          IconButton(
            key: const Key('live.settings'),
            tooltip: l.camerasSettings,
            icon: const Icon(CsIcons.gear),
            onPressed: state.camera == null
                ? null
                : () => unawaited(
                    context.push(
                      AppRoutes.cameraSettings(state.cameraId),
                      extra: state.camera,
                    ),
                  ),
          ),
        ],
        builder: (context, buttons) => Row(
          children: [
            ?buttons.leading,
            SizedBox(
              width: buttons.inStrip
                  ? SideStripScope.leftMargin(context, CsSpace.s16) - CsSpace.s4
                  : CsSpace.s4,
            ),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    state.camera?.name ?? '',
                    key: const Key('live.name'),
                    style: t.text.headline,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  AnimatedSwitcher(
                    duration: CsMotion.of(context, CsMotion.base),
                    // Keeps its line while the spinner has the words.
                    child: Text(
                      status.isEmpty ? '\u00A0' : status,
                      key: ValueKey(status),
                      style: t.text.caption,
                      semanticsLabel: status.isEmpty ? '' : null,
                    ),
                  ),
                ],
              ),
            ),
            ...buttons.actions,
          ],
        ),
      ),
    );
  }
}

/// The video: the last picture (the hero from the grid) under a shimmer
/// until the first frame, then the video cross-fades in.
/// Relay can be bought here: a build with Camstead cloud, a real hub, and
/// its owner (the relay is the linked owner account's; members never pay).
bool _canBuyRelay(HubRepository hub) =>
    GetIt.I.isRegistered<Env>() &&
    GetIt.I<Env>().accountsEnabled &&
    GetIt.I.isRegistered<PlansCubit>() &&
    !hub.isDemo &&
    hub.role == HubRole.owner;

class _VideoStage extends StatelessWidget {
  const _VideoStage({
    required this.state,
    required this.hub,
    required this.fullscreen,
    required this.onFullscreen,
  });

  final LiveState state;
  final HubRepository hub;
  final bool fullscreen;
  final VoidCallback onFullscreen;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final cubit = context.read<LiveCubit>();
    final relayLimit = state.failure?.kind == FailureKind.relayLimit;
    final getMore = relayLimit && !state.relayBack && _canBuyRelay(hub);
    final stream =
        state.camera?.stream(state.quality) ?? state.camera?.stream('sub');
    final playing = state.phase == LivePhase.playing;
    // Ring's video through Ring's cloud, not turned on (ADR 0061): a calm
    // panel instead of a failure, with the way to its settings.
    final cloudOff = state.cloudVideoOff && !playing;
    final failed = state.phase == LivePhase.failed && !cloudOff;
    // Live view off for this phone (ADR 0042): said, without Retry.
    final liveOff = state.failure?.code == LiveCubit.liveOffCode;
    // The phone can't decode the camera's H.265 (ADR 0049): said, with
    // what the owner can do, and Retry for after they did.
    final codec = state.failure?.code == LiveCubit.codecUnsupportedCode;
    // Phone only, off the home's Wi-Fi: no live view without a hub.
    final away = failed && !liveOff && !state.relayBack && _outOfReach(state);
    final private = state.private;
    final placeholder = state.placeholder;
    final radius = fullscreen ? BorderRadius.zero : t.radii.cardBr;
    final view = state.view;
    final reduce = CsMotion.reduce(context);
    final aspect = stream?.aspectRatio ?? 16 / 9;
    // On the full screen the video runs under the iPhone Duo's camera, a
    // case over its edge and a phone's cut-out; its buttons and badges don't.
    final safe = MediaQuery.viewPaddingOf(context);
    final clear = fullscreen
        ? LiveLayout.clearOfCamera(
            MediaQuery.sizeOf(context),
            safe.copyWith(
              left: math.max(
                safe.left,
                // The cross's own margin is s4.
                SideStripScope.leftMargin(context, CsSpace.s4) - CsSpace.s4,
              ),
            ),
            aspect,
          )
        : EdgeInsets.zero;
    final rtl = Directionality.of(context) == TextDirection.rtl;
    final clearStart = rtl ? clear.right : clear.left;
    final clearEnd = rtl ? clear.left : clear.right;
    return AspectRatio(
      aspectRatio: aspect,
      child: ClipRRect(
        borderRadius: radius,
        child: ColoredBox(
          color: c.scrim,
          child: Stack(
            fit: StackFit.expand,
            children: [
              // Pinch to zoom, double-tap for full screen (2026-12-04).
              ZoomableVideo(
                onDoubleTap: onFullscreen,
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    Hero(
                      tag: cameraHeroTag(state.cameraId),
                      child: placeholder == null || private
                          ? ColoredBox(color: c.surface)
                          : Image.memory(
                              placeholder,
                              fit: BoxFit.cover,
                              gaplessPlayback: true,
                              excludeFromSemantics: true,
                            ),
                    ),
                    // Connecting: the picture dims and a highlight sweeps across.
                    AnimatedOpacity(
                      opacity: playing ? 0 : 1,
                      duration: CsMotion.of(context, CsMotion.slow),
                      child: CsShimmer(
                        enabled: !playing && !failed && !private && !cloudOff,
                        child: ColoredBox(
                          color: c.scrim.withValues(alpha: 0.35),
                        ),
                      ),
                    ),
                    if (view != null)
                      AnimatedOpacity(
                        key: const Key('live.video'),
                        opacity: playing ? 1 : 0,
                        duration: CsMotion.of(context, CsMotion.slow),
                        curve: CsMotion.baseCurve,
                        child: view.buildView(context, fit: BoxFit.cover),
                      ),
                    // The hub's privacy zones (ADR 0112) over its video.
                    if (state.camera?.privacyZones case final zones?
                        when zones.isNotEmpty && !private)
                      PrivacyZonesOverlay(
                        areas: zones,
                        aspect: stream?.aspectRatio ?? 16 / 9,
                      ),
                  ],
                ),
              ),
              AnimatedSwitcher(
                duration: CsMotion.of(context, CsMotion.slow),
                child: private
                    ? _PrivacyPanel(
                        key: const Key('live.privacyPanel'),
                        busy: state.privacyBusy,
                        onTurnOff: cubit.controls
                            ? () => unawaited(cubit.setPrivacy(on: false))
                            : null,
                      )
                    : const SizedBox.shrink(),
              ),
              if (cloudOff && !private)
                CloudVideoOffPanel(
                  key: const Key('live.cloudVideoPanel'),
                  maker: state.camera?.cloudMaker ?? 'ring',
                  onSettings: cubit.manages && state.camera != null
                      ? () => unawaited(
                          context.push(
                            AppRoutes.cameraSettings(state.cameraId),
                            extra: state.camera,
                          ),
                        )
                      : null,
                ),
              if (failed)
                ColoredBox(
                  color: c.scrim.withValues(alpha: 0.6),
                  child: Center(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        // "Get more", the away buttons and the codec's
                        // helper take the icon's room (large text).
                        if (!getMore && !away && !codec) ...[
                          Icon(
                            state.relayBack
                                ? CsIconsFill.hourglassMedium
                                : liveOff
                                ? CsIconsFill.lockKey
                                : CsIconsFill.videoCameraSlash,
                            color: c.onScrim,
                            size: 32,
                          ),
                          const SizedBox(height: CsSpace.s8),
                        ],
                        Text(
                          state.relayBack
                              ? l.liveRelayBack
                              : liveOff
                              ? l.shareDeviceLiveOff
                              : _videoFailure(l, state),
                          key: const Key('live.failureText'),
                          style: t.text.label.copyWith(color: c.onScrim),
                          textAlign: TextAlign.center,
                        ),
                        if (liveOff) ...[
                          const SizedBox(height: CsSpace.s4),
                          Text(
                            l.shareDeviceLiveOffHelper,
                            key: const Key('live.liveOff'),
                            style: t.text.caption.copyWith(color: c.onScrim),
                            textAlign: TextAlign.center,
                          ),
                        ],
                        if (codec && !away) ...[
                          const SizedBox(height: CsSpace.s4),
                          Text(
                            l.liveCodecUnsupportedHelper,
                            key: const Key('live.codecHelper'),
                            style: t.text.caption.copyWith(color: c.onScrim),
                            textAlign: TextAlign.center,
                          ),
                        ],
                        // Phone only, off the home's Wi-Fi: no live view
                        // without a hub, the ways to one, and Retry.
                        if (away) ...[
                          const SizedBox(height: CsSpace.s4),
                          Text(
                            l.networkAwayHelper,
                            key: const Key('live.awayHelper'),
                            style: t.text.caption.copyWith(color: c.onScrim),
                            textAlign: TextAlign.center,
                          ),
                          const SizedBox(height: CsSpace.s12),
                          Wrap(
                            alignment: WrapAlignment.center,
                            spacing: CsSpace.s8,
                            runSpacing: CsSpace.s8,
                            children: [
                              // Set up a hub, this phone not offered
                              // (it's away; ADR 0103).
                              CsButton.secondary(
                                key: const Key('live.awaySetUpHub'),
                                label: l.pairingSetUpHub,
                                expand: false,
                                size: CsButtonSize.compact,
                                onPressed: () =>
                                    unawaited(context.push(HubSetupPaths.away)),
                              ),
                              // Large text has room for two in the video:
                              // Hub setup says the same in full.
                              if (MediaQuery.textScalerOf(context).scale(16) /
                                      16 <=
                                  1.3)
                                CsButton.secondary(
                                  key: const Key('live.awaySeeHow'),
                                  label: l.settingsHubOnlySeeHow,
                                  expand: false,
                                  size: CsButtonSize.compact,
                                  onPressed: () => unawaited(
                                    showNeedsHub(context, HubOnly.awayViewing),
                                  ),
                                ),
                              CsButton(
                                key: const Key('live.retry'),
                                label: l.commonRetry,
                                expand: false,
                                size: CsButtonSize.compact,
                                onPressed: () => unawaited(cubit.retry()),
                              ),
                            ],
                          ),
                        ],
                        // The owner can buy more relay right here (ADR 0016).
                        if (getMore) ...[
                          const SizedBox(height: CsSpace.s12),
                          CsButton(
                            key: const Key('live.getMore'),
                            label: l.plansGetMore,
                            icon: CsIconsFill.lightning,
                            expand: false,
                            size: CsButtonSize.compact,
                            onPressed: () => unawaited(() async {
                              final bought = await showGetMoreSheet(
                                context,
                                relay: hub.relay,
                              );
                              if (bought) await cubit.retryAfterPurchase();
                            }()),
                          ),
                        ],
                        // With "Get more", its sheet says when it resets.
                        if (relayLimit &&
                            !state.relayBack &&
                            !getMore &&
                            cubit.relayResetsAt != null) ...[
                          const SizedBox(height: CsSpace.s4),
                          Text(
                            l.liveRelayResets(
                              DateFormat.MMMd(
                                Localizations.localeOf(context).toString(),
                              ).format(cubit.relayResetsAt!.toUtc()),
                            ),
                            key: const Key('live.relayResets'),
                            style: t.text.caption.copyWith(color: c.onScrim),
                            textAlign: TextAlign.center,
                          ),
                        ],
                        // At the relay limit, retrying can't help until it resets.
                        // The owner switches the camera to H.264 right
                        // here (the same switch as Camera settings).
                        if (codec && !away && cubit.canSwitchCodec) ...[
                          const SizedBox(height: CsSpace.s12),
                          CsButton(
                            key: const Key('live.codecSwitch'),
                            label: l.codecSwitch,
                            expand: false,
                            size: CsButtonSize.compact,
                            loading: state.codecBusy,
                            onPressed: () =>
                                unawaited(_switchCodec(context, cubit)),
                          ),
                        ],
                        if (state.failure?.kind != FailureKind.relayLimit &&
                            !liveOff &&
                            !away &&
                            !(codec && cubit.canSwitchCodec)) ...[
                          const SizedBox(height: CsSpace.s12),
                          CsButton(
                            key: const Key('live.retry'),
                            label: l.commonRetry,
                            expand: false,
                            size: CsButtonSize.compact,
                            onPressed: () => unawaited(cubit.retry()),
                          ),
                        ],
                      ],
                    ),
                  ),
                ),
              // Waiting for the video: a spinner and the words. Over a picture
              // (the alert's, the camera's last, a frozen frame) one small
              // pill near the bottom, so a visitor stays in view; with none,
              // a card in the middle. Gone with the first frame.
              AnimatedSwitcher(
                duration: CsMotion.of(context, CsMotion.slow),
                child: _waitsForVideo(state) || _reconnects(state)
                    ? _Waiting(
                        key: const Key('live.connecting'),
                        words: _reconnects(state)
                            ? l.liveReconnecting
                            : cubit.away
                            ? l.liveConnectingAway
                            : l.liveConnecting,
                        ringBar: state.ringing,
                        pill: _reconnects(state) || placeholder != null,
                      )
                    : const SizedBox.shrink(),
              ),
              // A sleeping camera has nothing to switch or hear: only the
              // panel. Nor has one whose video through its maker's cloud
              // is off (ADR 0061).
              if (!private && !cloudOff) ...[
                // No video to call live (and large text would run the
                // badge over the headline).
                if (!(codec && failed))
                  PositionedDirectional(
                    top: CsSpace.s12 + clear.top,
                    start:
                        clearStart +
                        (fullscreen ? CsSpace.s48 + CsSpace.s12 : CsSpace.s12),
                    child: CsLiveBadge(label: l.liveBadge, active: playing),
                  ),
                PositionedDirectional(
                  top: CsSpace.s8 + clear.top,
                  end: CsSpace.s8 + clearEnd,
                  child: Row(
                    children: [
                      // HD only where this phone plays it (ADR 0049).
                      if (state.hdPlayable)
                        _HdChip(
                          hd: state.hd,
                          switching: state.switching,
                          // A recording keeps the stream it started on.
                          enabled:
                              playing &&
                              !state.recording.active &&
                              !state.recordBusy,
                          onTap: cubit.toggleHd,
                        ),
                    ],
                  ),
                ),
                PositionedDirectional(
                  bottom: CsSpace.s4,
                  end: CsSpace.s4 + clearEnd,
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (fullscreen && cubit.controls)
                        Stack(
                          alignment: Alignment.center,
                          children: [
                            CsCircleButton(
                              key: const Key('live.record'),
                              icon: state.recording.starting
                                  ? CsIconsBold.x
                                  : state.recording.active
                                  ? CsIconsBold.stop
                                  : CsIconsBold.record,
                              variant: CsCircleVariant.scrim,
                              size: CsSpace.s40,
                              semanticsLabel: state.recording.starting
                                  ? l.liveRecordCancel
                                  : state.recording.active
                                  ? l.liveRecordStop
                                  : l.liveRecord,
                              onPressed:
                                  !state.recordBusy &&
                                      (state.recording.active
                                          ? state.recording.canStop
                                          : playing)
                                  ? () => unawaited(cubit.toggleRecording())
                                  : null,
                            ),
                            // Not capturing yet (or the camera paused): a
                            // ring turns around the button.
                            if (state.recording.active &&
                                !state.recording.capturing)
                              IgnorePointer(
                                child: SizedBox.square(
                                  key: const Key('live.recordStarting'),
                                  dimension: CsSpace.s40,
                                  child: CircularProgressIndicator(
                                    strokeWidth: 2.4,
                                    color: t.colors.onScrim,
                                  ),
                                ),
                              ),
                          ],
                        ),
                      // Away in Phone only, nothing to hear or talk over,
                      // and See how and Retry need the room (large text).
                      // A Linux with no sound server: video only, said
                      // where the Sound button would be.
                      if (!away &&
                          !cubit.sound &&
                          (state.camera?.capabilities.audio ?? false))
                        const _NoSoundNote(),
                      if (!away &&
                          cubit.sound &&
                          (state.camera?.capabilities.audio ?? false))
                        CsCircleButton(
                          key: const Key('live.sound'),
                          icon: state.muted
                              ? CsIconsBold.speakerSlash
                              : CsIconsBold.speakerHigh,
                          variant: CsCircleVariant.scrim,
                          size: CsSpace.s40,
                          semanticsLabel: state.muted
                              ? l.liveUnmute
                              : l.liveMute,
                          onPressed: playing || !state.muted
                              ? cubit.toggleSound
                              : null,
                        ),
                      if (!away &&
                          cubit.controls &&
                          cubit.sound &&
                          (state.camera?.capabilities.talk ?? false))
                        CsCircleButton(
                          key: const Key('live.talk'),
                          icon: state.talking
                              ? CsIconsFill.microphone
                              : CsIconsBold.microphone,
                          // Talking shows: the camera hears this phone.
                          variant: state.talking
                              ? CsCircleVariant.primary
                              : CsCircleVariant.scrim,
                          size: CsSpace.s40,
                          semanticsLabel: state.talking || state.talkBusy
                              ? l.liveStopTalk
                              : l.liveTalk,
                          onPressed: playing || state.talkBusy
                              ? () => unawaited(
                                  state.talking || state.talkBusy
                                      ? cubit.stopTalk()
                                      : cubit.startTalk(),
                                )
                              : null,
                        ),
                      CsCircleButton(
                        key: const Key('live.fullscreen'),
                        icon: fullscreen
                            ? CsIconsBold.cornersIn
                            : CsIconsBold.cornersOut,
                        variant: CsCircleVariant.scrim,
                        size: CsSpace.s40,
                        semanticsLabel: fullscreen
                            ? l.liveExitFullscreen
                            : l.liveFullscreen,
                        onPressed: onFullscreen,
                      ),
                    ],
                  ),
                ),
              ],
              if (fullscreen)
                PositionedDirectional(
                  top: CsSpace.s4 + clear.top,
                  start: CsSpace.s4 + clearStart,
                  child: CsCircleButton(
                    icon: CsIconsBold.x,
                    variant: CsCircleVariant.scrim,
                    size: 40,
                    semanticsLabel: l.liveExitFullscreen,
                    onPressed: onFullscreen,
                  ),
                ),
              if (!reduce && state.ptz != null)
                IgnorePointer(
                  child: Align(
                    alignment: _alignFor(state.ptz!),
                    child: Padding(
                      padding: const EdgeInsets.all(CsSpace.s16),
                      child: CsPop(
                        key: ValueKey(state.ptz),
                        child: Icon(
                          CsIconsFill.caretDoubleRight,
                          color: c.onScrim.withValues(alpha: 0.85),
                          size: 28,
                          textDirection: TextDirection.ltr,
                        ),
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  static Alignment _alignFor(PtzDirection d) => switch (d) {
    PtzDirection.left => Alignment.centerLeft,
    PtzDirection.right => Alignment.centerRight,
    PtzDirection.up => Alignment.topCenter,
    PtzDirection.down => Alignment.bottomCenter,
    PtzDirection.leftUp => Alignment.topLeft,
    PtzDirection.leftDown => Alignment.bottomLeft,
    PtzDirection.rightUp => Alignment.topRight,
    PtzDirection.rightDown => Alignment.bottomRight,
  };
}

/// Asks, then switches the camera to H.264 and opens the video again (the
/// confirm and toast are Camera settings' own).
Future<void> _switchCodec(BuildContext context, LiveCubit cubit) async {
  final l = context.l10n;
  final ok = await showCsConfirm(
    context,
    title: l.codecSwitchTitle,
    helper: l.codecSwitchHelper,
    confirmLabel: l.codecSwitch,
    cancelLabel: l.commonCancel,
    destructive: false,
    confirmKey: const Key('live.codecSwitch.confirm'),
  );
  if (!ok || !context.mounted) return;
  final failure = await cubit.switchToH264();
  if (!context.mounted) return;
  if (failure == null) {
    CsToast.show(context, l.codecSwitched, kind: CsToastKind.success);
  } else {
    showFailure(context, failure);
  }
}

/// The spinner and its words over the video while it connects or
/// reconnects. Over a picture ([pill]) it is one small pill near the
/// bottom, above the buttons there, so a visitor's head and chest stay in
/// view; with no picture it is a card in the middle. With a ring's Talk and
/// Dismiss over the bottom of the screen ([ringBar]; the full screen too)
/// it keeps clear of them: it measures where it is and lifts out of what
/// the bar covers.
class _Waiting extends StatefulWidget {
  const _Waiting({
    required this.words,
    required this.ringBar,
    required this.pill,
    super.key,
  });
  final String words;
  final bool ringBar;
  final bool pill;

  @override
  State<_Waiting> createState() => _WaitingState();
}

class _WaitingState extends State<_Waiting> {
  double _lift = 0;

  void _measure() {
    if (!mounted) return;
    var lift = 0.0;
    final box = context.findRenderObject();
    // The page's bottom edge, where the bar sits: the navigator's, in the
    // same coordinates as this (a window may be placed anywhere).
    final page = Navigator.maybeOf(context)?.context.findRenderObject();
    if (widget.ringBar &&
        box is RenderBox &&
        box.hasSize &&
        page is RenderBox &&
        page.hasSize) {
      final bottom = box.localToGlobal(Offset(0, box.size.height)).dy;
      final pageBottom = page.localToGlobal(Offset(0, page.size.height)).dy;
      final barTop = pageBottom - _RingBar.height(context);
      lift = (bottom - barTop).clamp(0.0, box.size.height);
    }
    if ((lift - _lift).abs() > 0.5) setState(() => _lift = lift);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    WidgetsBinding.instance.addPostFrameCallback((_) => _measure());
    final words = Text(
      widget.words,
      key: const Key('live.connectingText'),
      style: t.text.label.copyWith(color: c.onScrim),
      textAlign: TextAlign.center,
    );
    final Widget shown = widget.pill
        ? DecoratedBox(
            key: const Key('live.waitingPill'),
            // The scrim of the buttons beside it.
            decoration: BoxDecoration(
              color: c.scrim.withValues(alpha: 0.55),
              borderRadius: t.radii.pillBr,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: CsSpace.s16,
                vertical: CsSpace.s8,
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const CsSpinner(key: Key('live.spinner'), onMedia: true),
                  const SizedBox(width: CsSpace.s12),
                  words,
                ],
              ),
            ),
          )
        : DecoratedBox(
            decoration: BoxDecoration(
              color: c.scrim.withValues(alpha: 0.6),
              borderRadius: t.radii.cardBr,
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: CsSpace.s20,
                vertical: CsSpace.s16,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const CsSpinner(
                    key: Key('live.spinner'),
                    size: CsSpace.s40,
                    onMedia: true,
                  ),
                  const SizedBox(height: CsSpace.s12),
                  words,
                ],
              ),
            ),
          );
    // A video too small for it (a phone on its side, large text) shrinks it
    // rather than cutting it.
    final fitted = FittedBox(
      fit: BoxFit.scaleDown,
      child: Semantics(liveRegion: true, container: true, child: shown),
    );
    if (!widget.pill) {
      return IgnorePointer(
        child: Padding(
          padding: EdgeInsets.only(bottom: _lift),
          child: Center(child: fitted),
        ),
      );
    }
    // The pill: above the row of buttons, or just above the ring's bar when
    // that covers them; below the badges, smaller when little is left, but
    // never under three quarters of its size (a phone on its side at large
    // text: the badges then sit over its top).
    const row = CsSpace.s4 + _buttonRow;
    final bottom = math.max(row, _lift) + CsSpace.s8;
    final least =
        0.75 *
        (MediaQuery.textScalerOf(context).scale(_pillLine) + 2 * CsSpace.s8);
    return IgnorePointer(
      child: LayoutBuilder(
        builder: (context, box) => Padding(
          padding: EdgeInsets.fromLTRB(
            CsSpace.s12,
            (box.maxHeight - bottom - least).clamp(0.0, row),
            CsSpace.s12,
            bottom,
          ),
          child: Align(alignment: Alignment.bottomCenter, child: fitted),
        ),
      ),
    );
  }

  /// The pill's line: its words (the label style's 18) or its spinner.
  static const _pillLine = 20.0;

  /// The buttons along the video's bottom, and the badges along its top:
  /// one touch target high.
  static const _buttonRow = 48.0;
}

/// Over the video while the camera sleeps: no old picture, one way back.
class _PrivacyPanel extends StatelessWidget {
  const _PrivacyPanel({required this.busy, this.onTurnOff, super.key});

  final bool busy;

  /// Null for viewers and guests (they can't wake the camera).
  final VoidCallback? onTurnOff;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    return ColoredBox(
      color: c.surface,
      child: Center(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(CsSpace.s12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              CsPop(child: Icon(CsIconsFill.eyeSlash, color: c.ink, size: 32)),
              const SizedBox(height: CsSpace.s8),
              Text(
                l.livePrivacyOn,
                style: t.text.headline,
                textAlign: TextAlign.center,
              ),
              Text(
                l.livePrivacyAsleep,
                style: t.text.caption,
                textAlign: TextAlign.center,
              ),
              if (onTurnOff != null) ...[
                const SizedBox(height: CsSpace.s12),
                CsButton(
                  key: const Key('live.privacyOff'),
                  label: l.livePrivacyTurnOff,
                  expand: false,
                  size: CsButtonSize.compact,
                  loading: busy,
                  onPressed: busy ? null : onTurnOff,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _HdChip extends StatelessWidget {
  const _HdChip({
    required this.hd,
    required this.switching,
    required this.enabled,
    required this.onTap,
  });

  final bool hd;
  final bool switching;
  final bool enabled;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    return CsPressable(
      key: const Key('live.hd'),
      onTap: enabled && !switching ? onTap : null,
      haptic: CsPressHaptic.selection,
      semanticsLabel: hd ? l.liveSwitchSd : l.liveSwitchHd,
      child: AnimatedContainer(
        duration: CsMotion.of(context, CsMotion.fast),
        constraints: const BoxConstraints(minHeight: 36, minWidth: 48),
        padding: const EdgeInsets.symmetric(horizontal: CsSpace.s12),
        decoration: BoxDecoration(
          color: hd ? c.onScrim : c.scrim.withValues(alpha: CsOpacity.dimmed),
          borderRadius: t.radii.pillBr,
        ),
        child: Center(
          widthFactor: 1,
          child: switching
              ? SizedBox.square(
                  dimension: 14,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    color: hd ? c.scrim : c.onScrim,
                  ),
                )
              : Text(
                  l.liveHd,
                  style: t.text.chipLabel.copyWith(
                    color: hd ? c.scrim : c.onScrim,
                  ),
                ),
        ),
      ),
    );
  }
}

/// Where the Sound button would be, on a computer with no sound server (a
/// Linux without PulseAudio or PipeWire): the video plays, silent. At large
/// text the icon alone (its words on hover), so it stays beside the buttons.
class _NoSoundNote extends StatelessWidget {
  const _NoSoundNote();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final label = context.l10n.liveNoSound;
    final iconOnly = MediaQuery.textScalerOf(context).scale(10) > 13;
    final note = Semantics(
      label: label,
      excludeSemantics: true,
      child: Container(
        key: const Key('live.noSound'),
        constraints: const BoxConstraints(minHeight: CsSpace.s40),
        padding: const EdgeInsets.symmetric(horizontal: CsSpace.s12),
        margin: const EdgeInsetsDirectional.only(end: CsSpace.s8),
        decoration: BoxDecoration(
          color: c.scrim.withValues(alpha: CsOpacity.dimmed),
          borderRadius: t.radii.pillBr,
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(CsIconsBold.speakerSlash, size: CsSpace.s16, color: c.onScrim),
            if (!iconOnly) ...[
              const SizedBox(width: CsSpace.s6),
              Text(
                label,
                maxLines: 1,
                style: t.text.chipLabel.copyWith(color: c.onScrim),
              ),
            ],
          ],
        ),
      ),
    );
    return iconOnly ? Tooltip(message: label, child: note) : note;
  }
}

/// Under the record button: the limits, "Starting…" until the hub writes
/// the camera's first keyframe, the time recorded since, or "Waiting for
/// video" while the camera sends none.
class _RecordStatus extends StatelessWidget {
  const _RecordStatus({required this.state});
  final LiveState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final r = state.recording;
    if (!r.active) {
      // A hub that keeps the camera's sound says so, with its longer limit.
      return CsFootnote(
        key: const Key('live.recordStatus'),
        r.withSound
            ? l.clipAudioRecordHint(r.limitSeconds ~/ 60)
            : l.liveRecordHint(r.limitSeconds ~/ 60),
      );
    }
    if (r.capturing) {
      final s = state.recordElapsed;
      return CsFootnote(
        key: const Key('live.recordStatus'),
        l.liveRecordingTime(
          '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}',
        ),
      );
    }
    return Padding(
      key: const Key('live.recordStatus'),
      padding: const EdgeInsets.fromLTRB(CsSpace.s4, CsSpace.s8, CsSpace.s4, 0),
      child: Row(
        children: [
          SizedBox.square(
            dimension: CsSpace.s12,
            child: CircularProgressIndicator(
              strokeWidth: 2,
              color: t.colors.inkMuted,
            ),
          ),
          const SizedBox(width: CsSpace.s8),
          Flexible(
            child: Text(
              r.starting ? l.liveRecordStarting : l.liveRecordWaiting,
              style: t.text.caption,
            ),
          ),
        ],
      ),
    );
  }
}

class _Controls extends StatelessWidget {
  const _Controls({required this.state, required this.ptz});
  final LiveState state;

  /// The joystick and presets here (a wide window's side column); on a
  /// phone they're behind the Controls tile ([CameraTiles]).
  final bool ptz;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<LiveCubit>();
    final caps = state.camera?.capabilities;
    final online = state.camera?.isOnline ?? false;
    // Viewers and guests only watch: snapshots and the SD card stay.
    final controls = cubit.controls;
    // Live view off on this camera (ADR 0042, 0046): nothing that needs it.
    final live = cubit.hub.permissionsOn(state.cameraId).live;
    // No picture to steer or save: dimmed, like a disabled button.
    final noVideo =
        state.phase == LivePhase.failed &&
        state.failure?.code == LiveCubit.codecUnsupportedCode;
    // Who may invite (owners and admins, like the hub's POST /v1/invites).
    final share = cubit.manages && state.camera != null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (controls && live) ...[
          CsButton.secondary(
            key: const Key('live.record'),
            // Until the camera's first keyframe nothing is recorded: the
            // button cancels.
            label: state.recording.starting
                ? l.liveRecordCancel
                : state.recording.active
                ? l.liveRecordStop
                : l.liveRecord,
            icon: state.recording.starting
                ? CsIconsBold.x
                : state.recording.active
                ? CsIconsBold.stop
                : CsIconsBold.record,
            loading: state.recordBusy,
            onPressed: state.recording.active
                ? state.recording.canStop
                      ? () => unawaited(cubit.toggleRecording())
                      : null
                : state.phase == LivePhase.playing
                ? () => unawaited(cubit.toggleRecording())
                : null,
          ),
          _RecordStatus(state: state),
          const SizedBox(height: CsSpace.s20),
        ],
        if (ptz && controls && live && caps != null && caps.canMove && online)
          LivePtzPanel(state: state),
        _Actions(
          snapshot: !live || (caps != null && !caps.snapshot)
              ? null
              : CsButton.secondary(
                  key: const Key('live.snapshot'),
                  label: l.liveSnapshot,
                  icon: CsIconsBold.camera,
                  loading: state.snapshotBusy,
                  onPressed: online && !noVideo
                      ? () => unawaited(cubit.takeSnapshot())
                      : null,
                ),
          siren: controls && (caps?.siren ?? false)
              ? CsHoldButton(
                  key: const Key('live.siren'),
                  label: l.liveSiren,
                  hint: l.liveSirenHint,
                  icon: CsIconsFill.siren,
                  busy: state.sirenBusy,
                  // A sleeping camera can still sound its siren.
                  onConfirmed: online || state.private
                      ? () => unawaited(cubit.siren())
                      : null,
                )
              : null,
        ),
        if ((controls && (caps?.light ?? false)) ||
            (controls && (caps?.privacy ?? false)) ||
            (caps?.sdCard ?? false) ||
            share) ...[
          const SizedBox(height: CsSpace.s20),
          CsGroup(
            children: [
              if (caps?.sdCard ?? false)
                CsRow(
                  key: const Key('live.recordings'),
                  icon: CsIcons.filmStrip,
                  title: l.recordingsSdCard,
                  subtitle: l.recordingsSdCardHint,
                  // Live video pauses meanwhile: the camera serves its card
                  // slowly, and more slowly still while streaming.
                  onTap: () => unawaited(() async {
                    await cubit.pause();
                    if (!context.mounted) return;
                    await context.push(
                      AppRoutes.recordings(state.cameraId),
                      extra: state.camera?.name,
                    );
                    cubit.resume();
                  }()),
                ),
              if (controls && (caps?.light ?? false))
                CsSwitchRow(
                  key: const Key('live.light'),
                  icon: CsIcons.lightbulb,
                  title: l.liveLight,
                  subtitle: switch (state.light?.brightness) {
                    final int b => l.liveLightBrightness(b),
                    null => l.liveLightHint,
                  },
                  value: state.light?.on ?? false,
                  onChanged: state.light != null && !state.lightBusy
                      ? (on) => unawaited(cubit.setLight(on: on))
                      : null,
                ),
              if (controls && (caps?.privacy ?? false))
                CsSwitchRow(
                  key: const Key('live.privacy'),
                  icon: CsIcons.eyeSlash,
                  title: l.livePrivacy,
                  subtitle: l.livePrivacyHint,
                  value: state.private,
                  onChanged: (online || state.private) && !state.privacyBusy
                      ? (on) => unawaited(cubit.setPrivacy(on: on))
                      : null,
                ),
              if (share) _ShareRow(cameraId: state.cameraId),
              // The gear's page, from where the thumb is.
              if (share)
                CsRow(
                  key: const Key('live.allSettings'),
                  icon: CsIcons.gear,
                  title: l.liveSettings,
                  subtitle: l.liveSettingsHint,
                  onTap: () => unawaited(
                    context.push(
                      AppRoutes.cameraSettings(state.cameraId),
                      extra: state.camera,
                    ),
                  ),
                ),
            ],
          ),
        ],
      ],
    );
  }
}

/// Share this camera: the invite, started at this camera alone (ADR 0009,
/// 0042). In Phone only there is no hub at home to let someone in yet, so
/// it says so and opens Set up a hub.
class _ShareRow extends StatelessWidget {
  const _ShareRow({required this.cameraId});
  final String cameraId;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final needsHub = phoneOnlyActive();
    return CsRow(
      key: const Key('live.share'),
      icon: CsIcons.userPlus,
      title: l.liveShare,
      subtitle: needsHub ? l.settingsHubOnlyBadge : l.liveShareHint,
      onTap: () => unawaited(
        context.push(
          needsHub ? HubSetupPaths.root : SharingPaths.inviteCamera(cameraId),
        ),
      ),
    );
  }
}

class _RecentEvents extends StatelessWidget {
  const _RecentEvents({required this.state, required this.hub});
  final LiveState state;
  final HubRepository hub;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    // History off on this camera (ADR 0042, 0046): one line instead.
    if (!hub.permissionsOn(state.cameraId).history) {
      return Padding(
        padding: const EdgeInsets.only(top: CsSpace.s16),
        child: CsNotice(
          l.perCameraNoHistoryHere,
          icon: CsIconsFill.lockKey,
          key: const Key('live.historyOff'),
        ),
      );
    }
    // Still loading: nothing yet. None: say so, rather than an empty gap.
    if (state.events.isEmpty) {
      if (!state.eventsLoaded) return const SizedBox.shrink();
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          CsSectionHeader(title: l.liveRecent),
          Text(
            l.liveNoEvents,
            key: const Key('live.noEvents'),
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
        ],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // This camera's whole history, one tap away (finding 12).
        CsSectionHeader(
          title: l.liveRecent,
          actionLabel: l.liveSeeAll,
          actionKey: const Key('live.seeAll'),
          onAction: () => context.go(AppRoutes.historyOf(state.cameraId)),
        ),
        SizedBox(
          // The picture and a caption line: the line grows with the text.
          height: CsSize.eventStripHeight + CsSize.lineGrowth(context),
          child: CsEdgeRow(
            child: ListView.separated(
              key: const Key('live.events'),
              padding: EdgeInsets.zero,
              scrollDirection: Axis.horizontal,
              clipBehavior: Clip.none,
              itemCount: state.events.length,
              separatorBuilder: (_, _) => const SizedBox(width: CsSpace.s12),
              itemBuilder: (context, i) {
                final e = state.events[i];
                return CsEntrance(
                  index: i,
                  child: CsPressable(
                    key: Key('live.event.${e.id}'),
                    semanticsLabel:
                        '${kindLabel(l, e.kind)}, ${timeAgo(l, e.startedAt, now, locale)}',
                    onTap: () => unawaited(
                      context.push(
                        AppRoutes.event(e.id),
                        extra: EventRouteArgs(event: e, heroScope: 'live'),
                      ),
                    ),
                    child: SizedBox(
                      width: 150,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          ClipRRect(
                            borderRadius: t.radii.tileBr,
                            child: SizedBox(
                              height: 90,
                              width: 150,
                              child: Stack(
                                fit: StackFit.expand,
                                children: [
                                  Hero(
                                    tag: eventHeroTag(e.id, 'live'),
                                    child: EventPicture(hub: hub, event: e),
                                  ),
                                  PositionedDirectional(
                                    top: CsSpace.s6,
                                    start: CsSpace.s6,
                                    child: CsActivityBadge(
                                      kind: e.kind,
                                      label: kindLabel(l, e.kind),
                                    ),
                                  ),
                                  if (e.hasClip)
                                    const PositionedDirectional(
                                      end: CsSpace.s6,
                                      bottom: CsSpace.s6,
                                      child: CsClipBadge(),
                                    ),
                                ],
                              ),
                            ),
                          ),
                          const SizedBox(height: CsSpace.s6),
                          Text(
                            timeAgo(l, e.startedAt, now, locale),
                            style: t.text.caption,
                          ),
                        ],
                      ),
                    ),
                  ),
                );
              },
            ),
          ),
        ),
      ],
    );
  }
}

/// Snapshot and siren side by side; stacked when the text is large.
class _Actions extends StatelessWidget {
  const _Actions({this.snapshot, this.siren});
  final Widget? snapshot;
  final Widget? siren;

  @override
  Widget build(BuildContext context) {
    final s = siren;
    final snapshot = this.snapshot;
    if (s == null || snapshot == null) {
      return s ?? snapshot ?? const SizedBox.shrink();
    }
    if (MediaQuery.textScalerOf(context).scale(10) > 13) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          snapshot,
          const SizedBox(height: CsSpace.s12),
          s,
        ],
      );
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(child: snapshot),
        const SizedBox(width: CsSpace.s12),
        Expanded(child: s),
      ],
    );
  }
}

/// A tap on a ring opened the door's video with the microphone off: Talk
/// answers, Dismiss leaves (ADR 0023, 2026-12-17; over the full screen it only
/// hides the bar). Within the thumb's
/// reach, over the controls until one is chosen; the same bar over the full
/// screen.
class _RingBar extends StatelessWidget {
  const _RingBar({this.fullscreen = false});

  /// Over the full screen: Dismiss only hides the bar, the video stays as
  /// the person had it (they opened the full screen before the ring).
  final bool fullscreen;

  /// How much of the screen's bottom the bar covers: its padding, its
  /// buttons (one above the other at large text) and the safe area.
  static double height(BuildContext context) {
    final text = MediaQuery.textScalerOf(context).scale(16);
    final large = text / 16 > 1.5;
    // A large button grows with its label.
    final line = text * (context.cs.text.label.height ?? 1.25);
    final button = math.max(52, line + 2 * CsSpace.s8);
    return 2 * CsSpace.screen +
        (large ? 2 * button + CsSpace.s12 : button) +
        MediaQuery.paddingOf(context).bottom;
  }

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    final l = context.l10n;
    final cubit = context.read<LiveCubit>();
    final dismiss = CsButton.secondary(
      key: const Key('live.ringDismiss'),
      label: l.doorbellDismiss,
      icon: CsIconsBold.x,
      onPressed: () async {
        if (fullscreen) return cubit.dismissRing();
        if (!await Navigator.of(context).maybePop()) cubit.dismissRing();
      },
    );
    final talk = CsButton(
      key: const Key('live.ringTalk'),
      label: l.liveTalk,
      icon: CsIconsFill.microphone,
      onPressed: () => unawaited(CameraViewScreen.answerWhenUnlocked(cubit)),
    );
    // Large text: one above the other, Talk on top, so neither is cut.
    final large = MediaQuery.textScalerOf(context).scale(16) / 16 > 1.5;
    return Material(
      key: const Key('live.ringBar'),
      color: c.surface,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.all(CsSpace.screen),
          child: large
              ? Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    talk,
                    const SizedBox(height: CsSpace.s12),
                    dismiss,
                  ],
                )
              : Row(
                  children: [
                    Expanded(child: dismiss),
                    const SizedBox(width: CsSpace.s12),
                    Expanded(child: talk),
                  ],
                ),
        ),
      ),
    );
  }
}
