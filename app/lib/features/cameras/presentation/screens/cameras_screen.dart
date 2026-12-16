import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_status.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/widgets/hub_status.dart';
import 'package:camstead/features/account/presentation/widgets/terms_line.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/cameras/domain/camera_to_open.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_certificate.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_offline_sheet.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_passwords.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_sheets.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:camstead/features/cameras/presentation/widgets/empty_scan.dart';
import 'package:camstead/features/cameras/presentation/widgets/home_status.dart';
import 'package:camstead/features/cameras/presentation/widgets/mode_switch.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_offer.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:camstead/features/onboarding/presentation/widgets/setup_guide_card.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

class CamerasScreen extends StatelessWidget {
  const CamerasScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => MultiBlocProvider(
      providers: [
        BlocProvider(
          create: (_) {
            final cubit = GetIt.I<CamerasCubit>(param1: hub);
            unawaited(cubit.start());
            return cubit;
          },
        ),
        // The camera live beside the list (two panes, ADR 0108).
        BlocProvider(create: (_) => CsSelection<String>()),
        // "Finish setting up" and the alerts the status line reads.
        BlocProvider(
          create: (_) {
            final guide = GetIt.I<SetupGuideCubit>(param1: hub);
            unawaited(guide.start());
            return guide;
          },
        ),
      ],
      child: const CamerasPanes(),
    ),
  );
}

/// The cameras and, on a wide window, the selected one live beside them
/// ([CsListDetail]). A wide window opens a camera at once (the one watched
/// last, else the first online one: [cameraToOpen]) rather than asking to
/// pick one; once closed, the pane asks.
class CamerasPanes extends StatefulWidget {
  const CamerasPanes({this.live, super.key});

  /// The live view beside the list; [CameraViewScreen] by default (goldens
  /// give a seeded one).
  final Widget Function(String id, Camera? camera, Uint8List? picture)? live;

  @override
  State<CamerasPanes> createState() => _CamerasPanesState();
}

class _CamerasPanesState extends State<CamerasPanes> {
  /// A camera opened by itself once; after that only the user picks.
  var _opened = false;

  /// Also when the window gets its second pane later: the phone turned or
  /// unfolded (ADR 0122).
  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_opened || !CsListDetail.twoPanes(context)) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _openFirst(context.read<CamerasCubit>().state);
    });
  }

  LocalPrefs? get _prefs =>
      GetIt.I.isRegistered<LocalPrefs>() ? GetIt.I<LocalPrefs>() : null;

  /// Two panes and nothing open: the camera to watch, once.
  void _openFirst(CamerasState s) {
    if (_opened ||
        s.status != CamerasStatus.ready ||
        !CsListDetail.twoPanes(context)) {
      return;
    }
    _opened = true;
    final selection = context.read<CsSelection<String>>();
    final cubit = context.read<CamerasCubit>();
    if (selection.state != null || !cubit.canWatch) return;
    final id = cameraToOpen(
      s.cameras,
      last: _prefs?.getString(LocalPrefs.lastCamera(cubit.hubId)),
      canWatch: cubit.canWatchCamera,
    );
    if (id != null) selection.select(id);
  }

  /// Remembers the camera open beside the list for the next start.
  void _remember(String? id) {
    if (id == null) return;
    final prefs = _prefs;
    if (prefs == null) return;
    final hub = context.read<CamerasCubit>().hubId;
    unawaited(prefs.setString(LocalPrefs.lastCamera(hub), id));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final selection = context.watch<CsSelection<String>>();
    final id = selection.state;
    final s = context.read<CamerasCubit>().state;
    final camera = s.cameras.where((c) => c.id == id).firstOrNull;
    return MultiBlocListener(
      listeners: [
        BlocListener<CamerasCubit, CamerasState>(
          // A camera removed while open: back to the pick.
          listenWhen: (a, b) => a.cameras != b.cameras || a.status != b.status,
          listener: (context, s) {
            if (s.status == CamerasStatus.ready &&
                id != null &&
                s.cameras.every((c) => c.id != id)) {
              selection.clear();
            }
            _openFirst(s);
          },
        ),
        BlocListener<CsSelection<String>, String?>(
          listener: (context, id) => _remember(id),
        ),
      ],
      child: _panes(context, l, selection, id, camera, s),
    );
  }

  Widget _panes(
    BuildContext context,
    AppLocalizations l,
    CsSelection<String> selection,
    String? id,
    Camera? camera,
    CamerasState s,
  ) {
    return CsListDetail(
      list: const CamerasView(),
      detail: id == null
          ? null
          : KeyedSubtree(
              key: ValueKey('pane.camera.$id'),
              child:
                  widget.live?.call(id, camera, s.snapshots[id]) ??
                  CameraViewScreen(
                    cameraId: id,
                    camera: camera,
                    placeholder: s.snapshots[id],
                  ),
            ),
      empty: CsEmptyState.empty(
        key: const Key('cameras.pickOne'),
        icon: CsIconsFill.videoCamera,
        title: l.panesCameraTitle,
        helper: l.panesCameraHelper,
      ),
      onClose: ([_]) => selection.clear(),
    );
  }
}

class CamerasView extends StatefulWidget {
  const CamerasView({super.key});

  @override
  State<CamerasView> createState() => _CamerasViewState();
}

class _CamerasViewState extends State<CamerasView> with WidgetsBindingObserver {
  var _resumed = true;
  var _shown = true;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    WidgetsBinding.instance.addPostFrameCallback((_) => _maybeOfferLock());
  }

  /// Pictures refresh only while this tab is on screen and the app is in
  /// front (other tabs keep it alive offstage, with tickers off).
  void _sync() =>
      context.read<CamerasCubit>().setVisible(visible: _resumed && _shown);

  /// First time on the cameras after setting Camstead up: offer App lock,
  /// once, and only while this list is in front (not under Add camera,
  /// which Phone only opens right away), never in demo mode.
  var _lockOffered = false;
  void _maybeOfferLock() => unawaited(_calmMoment());

  bool get _inFront =>
      mounted && _shown && (ModalRoute.of(context)?.isCurrent ?? true);

  /// The home screen in front is a calm moment: "We've updated our terms"
  /// when due (never over live view, a doorbell, talk or an alert just
  /// opened, which cover this list), then the App lock offer.
  var _termsAsking = false;
  Future<void> _calmMoment() async {
    if (!_inFront || context.read<CamerasCubit>().isDemo) return;
    if (!_termsAsking) {
      _termsAsking = true;
      await askTermsIfDue(context, inFront: () => _inFront);
      _termsAsking = false;
    }
    if (_lockOffered || !mounted || !_shown) return;
    if (!(ModalRoute.of(context)?.isCurrent ?? true)) return;
    if (context.read<CamerasCubit>().isDemo) return;
    _lockOffered = true;
    unawaited(offerLockOnce(context));
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final shown = TickerMode.valuesOf(context).enabled;
    if (shown != _shown) {
      _shown = shown;
      _sync();
    }
    // Back in front (Add camera closed): the offer may be due now. The
    // route's state is a dependency too, so this runs when it changes.
    if (_shown && (ModalRoute.of(context)?.isCurrent ?? true)) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _maybeOfferLock());
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    _resumed = state == AppLifecycleState.resumed;
    _sync();
    // Back from the phone's settings: alerts may be allowed now.
    if (_resumed) unawaited(context.read<SetupGuideCubit?>()?.refreshAccess());
  }

  /// "Turn on" (status line, What's on): explains, asks, switches to Away
  /// and sends a test alert; then the line reads the new state.
  Future<void> _turnOnAlerts() async {
    final cubit = context.read<CamerasCubit>();
    final guide = context.read<SetupGuideCubit?>();
    await showAlertsSheet(
      context,
      hub: cubit.hub,
      mode: cubit.state.mode?.mode,
    );
    if (!mounted) return;
    unawaited(cubit.refresh());
    unawaited(guide?.refreshAccess());
  }

  HomeStatus _status(CamerasState s) => HomeStatus(
    cameras: s.cameras,
    mode: s.mode?.mode,
    controls: context.read<CamerasCubit>().role.controls,
    access:
        context.read<SetupGuideCubit?>()?.state.facts.access ??
        AlertAccess.notNeeded,
    awayReady: s.hub == null ? null : s.hub!.helperUrl != null,
    alerting: s.alerting(
      s.mode?.mode ?? HubMode.home,
      GetIt.I<AppClock>().now(),
    ),
  );

  /// The Alerts page, then the words here as it left them.
  Future<void> _openAlerts() async {
    final cubit = context.read<CamerasCubit>();
    await context.push(AlertsPaths.alerts);
    // A snooze from a notification isn't told to the open app.
    if (mounted) unawaited(cubit.refreshAlerts());
  }

  /// Alerts off: allow them on this phone first, else pick what alerts.
  void _fixAlerts(CamerasState s) =>
      unawaited(_status(s).phoneAllows ? _openAlerts() : _turnOnAlerts());

  Future<void> _whatsOn(CamerasState s) async {
    final cubit = context.read<CamerasCubit>();
    await showWhatsOn(
      context,
      status: _status(s),
      onAlerts: () => _fixAlerts(s),
      onAway: cubit.role.manages
          ? () => unawaited(context.push(AppRoutes.awaySetup))
          : null,
    );
  }

  /// The demo's "Set up": leave it, for Welcome or the paired hub.
  Future<void> _leaveDemo() async {
    final sessions = GetIt.I<HubSessions>();
    await sessions.leaveDemo();
    if (mounted && !sessions.hasHub) context.go(AppRoutes.welcome);
  }

  /// The offline sheet; a camera that answers again opens.
  Future<void> _offline(Camera camera, CamerasState s) async {
    final cubit = context.read<CamerasCubit>();
    final back = await showCameraOfflineSheet(
      context,
      hub: cubit.hub,
      camera: camera,
    );
    if (back == null || !mounted) return;
    CsToast.show(
      context,
      context.l10n.camerasOfflineBack(back.name),
      kind: CsToastKind.success,
    );
    unawaited(cubit.refresh());
    _open(back, s);
  }

  /// Beside the list on a wide window (ADR 0108), else today's page. A page
  /// pushed on a phone clears the pick, so a window that widens under it
  /// doesn't open the same camera twice.
  void _open(Camera camera, CamerasState s) {
    // Offline: why, and a way to check it (finding 11), rather than a
    // live view that can't start.
    if (camera.status == CameraStatus.offline &&
        camera.certificateChanged == null &&
        !s.away) {
      unawaited(_offline(camera, s));
      return;
    }
    final selection = context.read<CsSelection<String>?>();
    if (selection != null && CsListDetail.twoPanes(context)) {
      selection.select(camera.id);
      return;
    }
    selection?.clear();
    unawaited(
      context.push(
        AppRoutes.camera(camera.id),
        extra: CameraViewArgs(camera: camera, snapshot: s.snapshots[camera.id]),
      ),
    );
  }

  /// A long press: what can be done with this camera, right here.
  Future<void> _actions(Camera camera) async {
    final cubit = context.read<CamerasCubit>();
    final action = await showCameraActions(
      context,
      camera: camera,
      manages: cubit.role.manages,
    );
    if (action == null || !mounted) return;
    switch (action) {
      case CameraAction.settings:
        // Shown at once, like from live view and Settings → Cameras.
        await context.push(AppRoutes.cameraSettings(camera.id), extra: camera);
        if (mounted) unawaited(cubit.refresh());
      case CameraAction.rename:
        await renameCameraFlow(
          context,
          camera,
          (name) => cubit.renameCamera(camera.id, name),
        );
      case CameraAction.groups:
        await pickCameraGroupsFlow(
          context,
          camera: camera,
          groups: cubit.state.groups,
          save: (ids) => cubit.setCameraGroups(camera.id, ids),
          create: (name) => cubit.createGroup(name, withCamera: camera.id),
        );
      case CameraAction.remove:
        await removeCameraFlow(
          context,
          camera,
          () => cubit.removeCamera(camera.id),
        );
    }
  }

  /// The cameras' passwords, one line each, then the list again.
  Future<void> _givePasswords() async {
    final cubit = context.read<CamerasCubit>();
    await showCameraPasswords(context, cubit.passwords());
    if (mounted) unawaited(cubit.refresh());
  }

  /// The first camera with a new certificate (ADR 0055): trust it or not.
  Future<void> _checkCertificate() async {
    final cubit = context.read<CamerasCubit>();
    final changed = cubit.certificatesChanged;
    if (changed.isEmpty) return;
    await askToTrust(context, changed.first, cubit.acceptCertificate);
  }

  /// A group's editor (name, cameras, delete), then the list again.
  Future<void> _editGroup(String path) async {
    final cubit = context.read<CamerasCubit>();
    await context.push(path);
    if (mounted) unawaited(cubit.refresh());
  }

  @override
  Widget build(BuildContext context) {
    final appearance = context.select<ThemeCubit, Appearance>(
      (c) => c.state.appearance,
    );
    final cubit = context.read<CamerasCubit>();
    final manages = cubit.role.manages;
    final now = GetIt.I<AppClock>().now();
    // The camera live beside the list (two panes).
    final picked = context.watch<CsSelection<String>?>()?.state;
    final selected = CsListDetail.twoPanes(context) ? picked : null;
    // The guide and the status line read the phone's alerts from here.
    final guide = context.watch<SetupGuideCubit?>()?.state;
    return BlocConsumer<CamerasCubit, CamerasState>(
      listenWhen: (a, b) =>
          a.effectId != b.effectId ||
          a.cameras != b.cameras ||
          a.mode != b.mode ||
          a.alerts != b.alerts ||
          a.hub != b.hub,
      listener: (context, s) {
        if (s.status == CamerasStatus.ready) {
          context.read<SetupGuideCubit?>()?.sync(
            cameras: s.cameras.length,
            mode: s.mode?.mode,
            alertsAtHome: (s.alertsIn(HubMode.home)?.on ?? 0) > 0,
            hub: s.hub,
          );
        }
        if (s.effect == CamerasEffect.modeFailed) {
          showFailure(context, s.failure);
        }
      },
      builder: (context, s) {
        final pad = CsLayout.inset(
          context,
          const EdgeInsets.symmetric(horizontal: CsSpace.screen),
        );
        return Scaffold(
          body: RefreshIndicator(
            onRefresh: cubit.refresh,
            edgeOffset: MediaQuery.paddingOf(context).top,
            child: CustomScrollView(
              key: const Key('cameras.list'),
              physics: const AlwaysScrollableScrollPhysics(),
              slivers: [
                SliverToBoxAdapter(
                  child: _Header(
                    state: s,
                    manages: manages,
                    controls: cubit.role.controls,
                    demo: cubit.isDemo,
                    onMode: (m) => unawaited(cubit.setMode(m)),
                    // How things stand, once the hub answered with cameras.
                    status:
                        guide != null &&
                            guide.loaded &&
                            s.status == CamerasStatus.ready &&
                            s.cameras.isNotEmpty
                        ? _status(s)
                        : null,
                    onStatus: () => unawaited(_whatsOn(s)),
                    onTurnOn: () => _fixAlerts(s),
                    onLeaveDemo: () => unawaited(_leaveDemo()),
                    // Several cameras live at once (ADR 0047).
                    onGrid: s.cameras.length > 1 && cubit.canWatch
                        ? () => unawaited(
                            context.push(
                              AppRoutes.liveGrid,
                              extra: LiveGridRouteArgs(pictures: s.snapshots),
                            ),
                          )
                        : null,
                  ),
                ),
                SliverToBoxAdapter(
                  child: AnimatedSize(
                    duration: CsMotion.of(context, CsMotion.base),
                    curve: CsMotion.baseCurve,
                    child: s.link == HubLink.offline && s.cameras.isNotEmpty
                        ? Padding(
                            padding: pad.add(
                              const EdgeInsets.only(bottom: CsSpace.s12),
                            ),
                            child: const _OfflineBanner(),
                          )
                        : const SizedBox(width: double.infinity),
                  ),
                ),
                // Phone only, and no camera answers: most likely away from
                // the home's Wi-Fi (ADR 0048).
                SliverToBoxAdapter(
                  child: AnimatedSize(
                    duration: CsMotion.of(context, CsMotion.base),
                    curve: CsMotion.baseCurve,
                    child: s.away
                        ? Padding(
                            padding: pad.add(
                              const EdgeInsets.only(bottom: CsSpace.s12),
                            ),
                            child: const _AwayBanner(),
                          )
                        : const SizedBox(width: double.infinity),
                  ),
                ),
                SliverToBoxAdapter(
                  child: AnimatedSize(
                    duration: CsMotion.of(context, CsMotion.base),
                    curve: CsMotion.baseCurve,
                    child: switch (cubit.wantPasswords.length) {
                      0 => const SizedBox(width: double.infinity),
                      final count => Padding(
                        padding: pad.add(
                          const EdgeInsets.only(bottom: CsSpace.s12),
                        ),
                        child: CameraPasswordsBanner(
                          count: count,
                          onTap: () => unawaited(_givePasswords()),
                        ),
                      ),
                    },
                  ),
                ),
                // RTSPS cameras with a new certificate (ADR 0055).
                SliverToBoxAdapter(
                  child: AnimatedSize(
                    duration: CsMotion.of(context, CsMotion.base),
                    curve: CsMotion.baseCurve,
                    child: switch (cubit.certificatesChanged.length) {
                      0 => const SizedBox(width: double.infinity),
                      final count => Padding(
                        padding: pad.add(
                          const EdgeInsets.only(bottom: CsSpace.s12),
                        ),
                        child: CameraCertificateBanner(
                          count: count,
                          onTap: () => unawaited(_checkCertificate()),
                        ),
                      ),
                    },
                  ),
                ),
                // "Finish setting up" (2026-12-04).
                if (guide != null)
                  SliverPadding(
                    padding: pad,
                    sliver: SliverToBoxAdapter(
                      child: SetupGuideCard(
                        manages: manages,
                        onChanged: () => unawaited(cubit.refresh()),
                      ),
                    ),
                  ),
                ..._body(context, s, appearance, manages, now, pad, selected),
                const SliverToBoxAdapter(child: SizedBox(height: CsSpace.s32)),
              ],
            ),
          ),
        );
      },
    );
  }

  List<Widget> _body(
    BuildContext context,
    CamerasState s,
    Appearance appearance,
    bool manages,
    DateTime now,
    EdgeInsetsGeometry pad,
    String? selected,
  ) {
    final l = context.l10n;
    final layout = appearance.grid;
    if (s.failure?.kind == FailureKind.outsideHours && s.cameras.isEmpty) {
      final from = s.accessFrom;
      final locale = Localizations.localeOf(context).toString();
      return [
        SliverFillRemaining(
          hasScrollBody: false,
          child: CsEmptyState(
            key: const Key('cameras.outsideHours'),
            icon: CsIconsFill.clockUser,
            title: from == null
                ? l.sharingPaused
                : l.sharingBackAt(
                    sameDay(from.toLocal(), now.toLocal())
                        ? clockTime(from, locale)
                        : '${DateFormat.E(locale).format(from.toLocal())} '
                              '${clockTime(from, locale)}',
                  ),
            helper: from == null
                ? l.sharingPausedHelper
                : l.sharingBackAtHelper,
            actionLabel: l.commonRetry,
            actionKey: const Key('cameras.retry'),
            onAction: () => unawaited(context.read<CamerasCubit>().refresh()),
          ),
        ),
      ];
    }
    if (s.status == CamerasStatus.failed && s.cameras.isEmpty) {
      return [
        SliverFillRemaining(
          hasScrollBody: false,
          child: CsEmptyState(
            icon: CsIconsFill.wifiSlash,
            title: failureText(l, s.failure),
            helper: l.camerasFailedHelper,
            actionLabel: l.commonRetry,
            actionKey: const Key('cameras.retry'),
            onAction: () => unawaited(context.read<CamerasCubit>().refresh()),
          ),
        ),
      ];
    }
    if (s.status == CamerasStatus.ready && s.cameras.isEmpty && manages) {
      // The scan starts here, and what it finds shows in place (finding 6).
      return [
        SliverFillRemaining(
          hasScrollBody: false,
          child: EmptyScan(hub: context.read<CamerasCubit>().hub),
        ),
      ];
    }
    if (s.status == CamerasStatus.ready && s.cameras.isEmpty) {
      return [
        SliverFillRemaining(
          hasScrollBody: false,
          child: CsEmptyState.empty(
            icon: CsIconsFill.videoCamera,
            title: l.camerasEmptyTitle,
            helper: manages ? l.camerasEmptyOwner : l.camerasEmptyMember,
            actionLabel: manages ? l.camerasAdd : null,
            actionKey: const Key('cameras.emptyAdd'),
            onAction: manages
                ? () => unawaited(context.push(AppRoutes.addCamera))
                : null,
          ),
        ),
      ];
    }
    final loading = s.status == CamerasStatus.loading && s.cameras.isEmpty;
    final sections = loading
        ? const <(String?, List<Camera>)>[(null, [])]
        : cameraSections(s.cameras, s.groups, other: l.sharingOtherCameras);
    var index = 0;
    final slivers = <Widget>[];
    for (final (title, cameras) in sections) {
      final count = loading ? 2 : cameras.length;
      final first = index;
      index += count;
      Widget item(int i) {
        if (loading) return CameraTileSkeleton(layout: layout);
        final c = cameras[i];
        return CsEntrance(
          index: first + i,
          child: CameraTile(
            camera: c,
            bytes: s.snapshots[c.id],
            snapshotAt: s.snapshotAt[c.id],
            layout: layout,
            overlays: appearance.overlays,
            now: now,
            away: s.away,
            selected: c.id == selected,
            onTap: () => _open(c, s),
            onLongPress: () => unawaited(_actions(c)),
          ),
        );
      }

      if (title != null) {
        // A group's section (not "other cameras"): owners and admins edit it.
        final group = title == l.sharingOtherCameras
            ? null
            : s.groups.where((g) => g.name == title).firstOrNull;
        slivers.add(
          SliverPadding(
            padding: pad,
            sliver: SliverToBoxAdapter(
              child: CsSectionHeader(
                key: Key('cameras.section.$title'),
                title: title,
                actionLabel: manages && group != null
                    ? l.camerasEditGroup
                    : null,
                actionKey: group == null
                    ? null
                    : Key('cameras.editGroup.${group.id}'),
                onAction: group == null
                    ? null
                    : () => unawaited(_editGroup(SharingPaths.group(group.id))),
              ),
            ),
          ),
        );
      }
      if (layout == GridLayout.grid) {
        final width = MediaQuery.sizeOf(context).width;
        final columns = (width / 300).floor().clamp(2, 4);
        slivers.add(
          SliverPadding(
            padding: pad,
            sliver: SliverGrid.builder(
              gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
                crossAxisCount: columns,
                mainAxisSpacing: CsSpace.s12,
                crossAxisSpacing: CsSpace.s12,
                childAspectRatio: 4 / 3,
              ),
              itemCount: count,
              itemBuilder: (context, i) => item(i),
            ),
          ),
        );
      } else {
        slivers.add(
          SliverPadding(
            padding: pad,
            sliver: SliverList.separated(
              itemCount: count,
              separatorBuilder: (_, _) => SizedBox(
                height: layout == GridLayout.large ? CsSpace.s16 : CsSpace.s8,
              ),
              itemBuilder: (context, i) => item(i),
            ),
          ),
        );
      }
    }
    // Owners and admins: put cameras in groups from here (ADR 0009).
    if (manages && !loading && s.cameras.isNotEmpty) {
      slivers.add(
        SliverPadding(
          padding: pad.add(const EdgeInsets.only(top: CsSpace.s16)),
          sliver: SliverToBoxAdapter(
            child: Center(
              child: CsButton.ghost(
                key: const Key('cameras.newGroup'),
                label: l.sharingNewGroup,
                icon: CsIcons.folderPlus,
                onPressed: () => unawaited(_editGroup(SharingPaths.newGroup)),
              ),
            ),
          ),
        ),
      );
    }
    return slivers;
  }
}

/// The grid's sections (ADR 0009): each group with cameras, in the owner's
/// order (a camera can be in several), then [other] for the rest. Without
/// groups, one untitled section.
List<(String?, List<Camera>)> cameraSections(
  List<Camera> cameras,
  List<Group> groups, {
  required String other,
}) {
  final byId = {for (final c in cameras) c.id: c};
  final sections = <(String?, List<Camera>)>[
    for (final g in groups)
      if (g.cameraIds.any(byId.containsKey))
        (
          g.name,
          [
            for (final c in cameras)
              if (g.cameraIds.contains(c.id)) c,
          ],
        ),
  ];
  if (sections.isEmpty) return [(null, cameras)];
  final grouped = {for (final g in groups) ...g.cameraIds};
  final rest = cameras.where((c) => !grouped.contains(c.id)).toList();
  if (rest.isNotEmpty) sections.add((other, rest));
  return sections;
}

class _Header extends StatelessWidget {
  const _Header({
    required this.state,
    required this.manages,
    required this.controls,
    required this.demo,
    required this.onMode,
    required this.onStatus,
    required this.onLeaveDemo,
    this.status,
    this.onTurnOn,
    this.onGrid,
  });

  final CamerasState state;

  /// The status line's facts; null hides it (loading, no cameras).
  final HomeStatus? status;
  final VoidCallback onStatus;
  final VoidCallback? onTurnOn;
  final VoidCallback onLeaveDemo;
  final bool manages;

  /// Opens the live grid; null hides it (one camera, or live view off).
  final VoidCallback? onGrid;

  /// Viewers and guests don't see Home/Away.
  final bool controls;
  final bool demo;
  final ValueChanged<HubMode> onMode;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final mode = state.mode?.mode;
    // "Front Door only", "2 cameras": what this phone picked for that mode.
    String alertsIn(HubMode m, String unknown) => switch (state.alertsIn(m)) {
      null => unknown,
      (on: 0, of: _, only: _) => l.modeHomeHelper,
      (:final on, :final of, only: _) when on == of =>
        of == 1 ? l.modeAwayHelper : l.alertsModeAll,
      // A long name doesn't fit beside the other card.
      (on: _, of: _, only: final name?) when name.length <= 14 =>
        l.alertsModeOnly(name),
      (:final on, of: _, only: _) => l.alertsModeSome(on),
    };
    final sessions = GetIt.I<HubSessions>();
    final canSwitch =
        sessions.hubs.length > 1 || (demo && sessions.hubs.isNotEmpty);
    return ModeWash(
      mode: mode,
      child: SafeArea(
        left: false,
        right: false,
        bottom: false,
        child: Padding(
          padding: CsLayout.inset(
            context,
            const EdgeInsets.fromLTRB(
              CsSpace.screen,
              CsSpace.s12,
              CsSpace.s12,
              CsSpace.s20,
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              SideStripButtons(
                actions: [
                  if (onGrid case final open?)
                    CsCircleButton(
                      key: const Key('cameras.grid'),
                      icon: CsIconsBold.squaresFour,
                      semanticsLabel: l.liveGridTitle,
                      onPressed: open,
                    ),
                  if (manages)
                    CsCircleButton(
                      key: const Key('cameras.add'),
                      icon: CsIconsBold.plus,
                      semanticsLabel: l.camerasAdd,
                      onPressed: () =>
                          unawaited(context.push(AppRoutes.addCamera)),
                    ),
                ],
                builder: (context, buttons) => Row(
                  children: [
                    Expanded(
                      child: CsPressable(
                        onTap: canSwitch ? () => _switchHub(context) : null,
                        pressedScale: 0.98,
                        haptic: CsPressHaptic.selection,
                        child: Row(
                          children: [
                            Flexible(
                              child: Text(
                                state.hub?.name ??
                                    sessions.activeHub?.name ??
                                    '',
                                key: const Key('cameras.hubName'),
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                // A big title on the top tabs (2026-12-04).
                                style: t.text.display,
                              ),
                            ),
                            if (canSwitch) ...[
                              const SizedBox(width: CsSpace.s4),
                              Icon(
                                CsIconsBold.caretDown,
                                size: 18,
                                color: t.colors.inkMuted,
                              ),
                            ],
                            const SizedBox(width: CsSpace.s8),
                            // How the hub is reached (ADR 0121): tap for why.
                            Builder(
                              builder: (context) {
                                final hub = context.read<CamerasCubit>().hub;
                                return HubStatusPill(
                                  status: HubStatus.from(
                                    link: state.link,
                                    route: hub.route,
                                    demo: demo,
                                    onDevice: hub.onDevice,
                                    lastSeen: hub.lastSeen,
                                  ),
                                  onTap: () => unawaited(
                                    showHubStatusSheet(context, hub),
                                  ),
                                );
                              },
                            ),
                          ],
                        ),
                      ),
                    ),
                    for (final (i, button) in buttons.actions.indexed) ...[
                      if (i > 0 && !buttons.inStrip)
                        const SizedBox(width: CsSpace.s8),
                      button,
                    ],
                  ],
                ),
              ),
              if (status case final status?)
                HomeStatusLine(
                  status: status,
                  onOpen: onStatus,
                  onTurnOn: onTurnOn,
                ),
              if (demo) ...[
                const SizedBox(height: CsSpace.s8),
                DemoBanner(onSetUp: onLeaveDemo),
              ],
              if (controls) ...[
                const SizedBox(height: CsSpace.s16),
                ModeSwitch(
                  key: const Key('cameras.mode'),
                  mode: mode,
                  homeLabel: l.modeHomeCard,
                  awayLabel: l.modeAwayCard,
                  homeHelper: alertsIn(HubMode.home, l.modeHomeHelper),
                  awayHelper: alertsIn(HubMode.away, l.modeAwayHelper),
                  onChanged: state.mode == null ? null : onMode,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }

  Future<void> _switchHub(BuildContext context) async {
    final sessions = GetIt.I<HubSessions>();
    final l = context.l10n;
    await showCsSheet<void>(
      context,
      title: l.camerasSwitchHub,
      builder: (ctx) => CsGroup(
        children: [
          for (final h in sessions.hubs)
            CsRow(
              key: Key('hub.${h.id}'),
              icon: CsIconsFill.houseLine,
              title: h.name,
              trailing: h.id == sessions.activeHub?.id && !sessions.isDemo
                  ? Icon(CsIconsFill.checkCircle, color: ctx.cs.colors.primary)
                  : null,
              onTap: () {
                Navigator.of(ctx).pop();
                unawaited(sessions.switchTo(h.id));
              },
            ),
          if (sessions.isDemo)
            CsRow(
              icon: CsIconsFill.sparkle,
              title: l.commonDemo,
              trailing: Icon(
                CsIconsFill.checkCircle,
                color: ctx.cs.colors.primary,
              ),
            ),
          CsRow(
            icon: CsIconsBold.plus,
            title: l.camerasPairAnother,
            onTap: () {
              Navigator.of(ctx).pop();
              unawaited(context.push(HubSetupPaths.pairOrGuide(sessions)));
            },
          ),
        ],
      ),
    );
  }
}

/// "Away from home? Live view away needs a hub", Hub setup under the words
/// (ADR 0103), and an info button for the ways to watch from anywhere.
class _AwayBanner extends StatelessWidget {
  const _AwayBanner();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('cameras.away'),
      flat: true,
      padding: const EdgeInsetsDirectional.fromSTEB(
        CsSpace.s16,
        CsSpace.s12,
        CsSpace.s4,
        CsSpace.s12,
      ),
      child: Row(
        children: [
          Icon(CsIconsFill.wifiSlash, color: t.colors.inkMuted),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(l.networkAwayTitle, style: t.text.label),
                Text(l.networkAwayHelper, style: t.text.caption),
                const SizedBox(height: CsSpace.s8),
                CsButton.secondary(
                  key: const Key('cameras.away.setUpHub'),
                  label: l.pairingSetUpHub,
                  icon: CsIconsFill.desktop,
                  size: CsButtonSize.compact,
                  expand: false,
                  onPressed: () => unawaited(context.push(HubSetupPaths.away)),
                ),
              ],
            ),
          ),
          IconButton(
            key: const Key('cameras.away.info'),
            tooltip: l.networkAwayInfo,
            icon: Icon(CsIcons.info, color: t.colors.inkMuted),
            onPressed: () =>
                unawaited(showNeedsHub(context, HubOnly.awayViewing)),
          ),
        ],
      ),
    );
  }
}

class _OfflineBanner extends StatelessWidget {
  const _OfflineBanner();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      flat: true,
      padding: const EdgeInsets.symmetric(
        horizontal: CsSpace.s16,
        vertical: CsSpace.s12,
      ),
      child: Row(
        children: [
          Icon(CsIconsFill.wifiSlash, color: t.colors.warning),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  phoneOnlyActive() ? l.offlineTitlePhone : l.offlineTitle,
                  style: t.text.label,
                ),
                Text(l.offlineHelper, style: t.text.caption),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
