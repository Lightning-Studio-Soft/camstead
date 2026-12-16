import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/admin/admin_routes.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/camera_rules/camera_rules_routes.dart';
import 'package:camstead/features/camera_wifi/camera_wifi_routes.dart';
import 'package:camstead/features/cameras/domain/camera_summary.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_summary_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_picture.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_sheets.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_summary_labels.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
// ---- media and storage (2026-10-17)
import 'package:camstead/features/card/card_routes.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/detection/presentation/cubit/busy_camera_cubit.dart';
import 'package:camstead/features/detection/presentation/widgets/busy_camera_row.dart';
import 'package:camstead/features/email/email_paths.dart';
import 'package:camstead/features/ftp/ftp_paths.dart';
import 'package:camstead/features/hub_recording/hub_recording_routes.dart';
import 'package:camstead/features/light/light_routes.dart';
import 'package:camstead/features/local_ai/local_ai_paths.dart';
import 'package:camstead/features/ptz/ptz_routes.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/features/siren/siren_routes.dart';
// ---- media and storage (2026-10-17)
import 'package:camstead/features/sound_alerts/sound_alerts_routes.dart';
import 'package:camstead/features/sounds/sounds_routes.dart';
import 'package:camstead/features/timelapse/timelapse_routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// One camera's settings, from its live view (the gear) or a long press on
/// it: name and groups, then a few sections (recording, detection,
/// controls, alerts and uploads, the camera's own settings), and remove.
class CameraSettingsScreen extends StatelessWidget {
  const CameraSettingsScreen({required this.cameraId, this.camera, super.key});
  final String cameraId;

  /// Shown at once while the hub's copy loads.
  final Camera? camera;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => MultiBlocProvider(
      providers: [
        BlocProvider(
          create: (_) {
            final cubit = CameraSettingsCubit(hub, cameraId, initial: camera);
            unawaited(cubit.load().then((_) => cubit.loadPicture()));
            return cubit;
          },
        ),
        // The rows' values (finding 17): owners and admins.
        // Read at once with the camera the page was given, else once the
        // hub's copy arrives (the listener below).
        if (hub.role.manages)
          BlocProvider(
            create: (_) {
              final summary = CameraSummaryCubit(hub);
              if (camera case final c?) unawaited(summary.load(c));
              return summary;
            },
          ),
        // A quiet row while it's a busy camera (ADR 0123).
        if (hub.role == HubRole.owner)
          BlocProvider(
            create: (_) {
              final busy = BusyCameraCubit(
                hub,
                TuneLog.of(hub),
                cameraId: cameraId,
              );
              unawaited(busy.load());
              return busy;
            },
          ),
      ],
      child: const CameraSettingsView(),
    ),
  );
}

class CameraSettingsView extends StatelessWidget {
  const CameraSettingsView({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocConsumer<CameraSettingsCubit, CameraSettingsState>(
      listenWhen: (a, b) =>
          (!a.removed && b.removed) || (a.camera == null && b.camera != null),
      listener: (context, s) {
        // Gone: back to the cameras, not to its live view.
        if (s.removed) {
          context.go(AppRoutes.cameras);
        } else if (s.camera case final camera?) {
          unawaited(context.read<CameraSummaryCubit?>()?.load(camera));
        }
      },
      builder: (context, s) {
        final camera = s.camera;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.camerasSettings)),
          body: SafeArea(
            left: false,
            right: false,
            child: camera == null
                ? (s.loading
                      ? const Center(child: CircularProgressIndicator())
                      : CsEmptyState(
                          icon: CsIcons.videoCamera,
                          title: failureText(l, s.failure),
                          actionLabel: l.commonRetry,
                          onAction: () => unawaited(
                            context.read<CameraSettingsCubit>().load(),
                          ),
                        ))
                : _Body(state: s, camera: camera),
          ),
        );
      },
    );
  }
}

/// One section of the page: its header, the rows this camera has, and how
/// many rows it left out because the camera has no such thing. Those are
/// never listed: one quiet line at the end of the page says so.
///
/// Rows that need a hub in Phone only, or that the hub does for a camera
/// that can't (email), stay, with their one line. A new row goes in its
/// section's builder below: [add] it, or [addIf] the camera has it.
final class _Section {
  _Section(this.id, [this.title]);

  /// `cameraSettings.section.<id>` (tests).
  final String id;

  /// None for the first one (the page's title says it).
  final String? title;
  final List<Widget> rows = [];
  int missing = 0;

  void add(Widget row) => rows.add(row);

  /// [row] when the camera [has] it; otherwise only counted.
  /// [counts]: false where the hub gives what the camera lacks (ADR 0112).
  void addIf(Widget Function() row, {required bool has, bool counts = true}) {
    if (has) {
      rows.add(row());
    } else if (counts) {
      missing++;
    }
  }
}

class _Body extends StatelessWidget {
  const _Body({required this.state, required this.camera});
  final CameraSettingsState state;
  final Camera camera;

  CameraCapabilities get _caps => camera.capabilities;

  /// One of its pages, then the rows' values read again.
  void _push(BuildContext context, String path, {Object? extra}) {
    final summary = context.read<CameraSummaryCubit?>();
    unawaited(() async {
      await context.push(path, extra: extra);
      await summary?.refresh();
    }());
  }

  /// The rows' values, when known (owners and admins).
  CameraSummary _summary(BuildContext context) =>
      context.watch<CameraSummaryCubit?>()?.state ?? CameraSummary.unknown;

  @override
  Widget build(BuildContext context) {
    final manages = context.read<CameraSettingsCubit>().role.manages;
    // Most used first. Members see the name and groups only.
    final sections = [
      _camera(context, manages: manages),
      if (manages) ...[
        _recording(context),
        _detection(context),
        _controls(context),
        _advanced(context),
      ],
    ];
    final shown = [
      for (final s in sections)
        if (s.rows.isNotEmpty) s,
    ];
    final missing = sections.fold(0, (n, s) => n + s.missing);
    Widget group(_Section s) =>
        CsGroup(key: Key('cameraSettings.section.${s.id}'), children: s.rows);
    final hero = _Hero(camera: camera, state: state);
    // A wide window: the camera and its name and groups on the left, the
    // rest beside it (2026-12-04: not one phone-wide column).
    final wide = MediaQuery.sizeOf(context).width >= CsLayout.expanded;
    final first = shown.firstOrNull;
    if (wide && first != null && first.title == null) {
      final rest = shown.skip(1).toList();
      return SingleChildScrollView(
        key: const Key('cameraSettings.wide'),
        padding: CsLayout.inset(
          context,
          const EdgeInsets.fromLTRB(
            CsSpace.s32,
            CsSpace.s8,
            CsSpace.s32,
            CsSpace.s32,
          ),
          max: CsLayout.maxWide,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SizedBox(
              width: CsLayout.sideColumn,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  hero,
                  const SizedBox(height: CsSpace.s16),
                  const BusyCameraView(named: false),
                  group(first),
                  ..._footer(context, manages: manages, missing: missing),
                ],
              ),
            ),
            const SizedBox(width: CsSpace.s32),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final (i, s) in rest.indexed) ...[
                    if (s.title case final title?)
                      CsSectionHeader(title: title)
                    else if (i > 0)
                      const SizedBox(height: CsSpace.s16),
                    group(s),
                  ],
                ],
              ),
            ),
          ],
        ),
      );
    }
    return ListView(
      padding: CsLayout.inset(
        context,
        const EdgeInsets.fromLTRB(
          CsSpace.screen,
          CsSpace.s8,
          CsSpace.screen,
          CsSpace.s32,
        ),
      ),
      children: [
        hero,
        const SizedBox(height: CsSpace.s16),
        const BusyCameraView(named: false),
        for (final (i, s) in shown.indexed) ...[
          if (s.title case final title?)
            CsSectionHeader(title: title)
          else if (i > 0)
            const SizedBox(height: CsSpace.s16),
          group(s),
        ],
        ..._footer(context, manages: manages, missing: missing),
      ],
    );
  }

  /// Under the rows: who may change them, what this camera lacks, Remove.
  List<Widget> _footer(
    BuildContext context, {
    required bool manages,
    required int missing,
  }) {
    final l = context.l10n;
    final cubit = context.read<CameraSettingsCubit>();
    return [
      if (!manages)
        CsFootnote(
          l.camerasManagersOnly,
          key: const Key('cameraSettings.readOnly'),
        ),
      if (missing > 0) ...[
        const SizedBox(height: CsSpace.s8),
        CsFootnote(
          l.camerasSomeMissing,
          key: const Key('cameraSettings.missing'),
        ),
      ],
      if (manages) ...[
        const SizedBox(height: CsSpace.s32),
        CsButton.destructive(
          key: const Key('cameraSettings.remove'),
          label: l.camerasRemoveCamera,
          onPressed: () =>
              unawaited(removeCameraFlow(context, camera, cubit.remove)),
        ),
      ],
    ];
  }

  /// Its name and groups: read only for members. A Ring camera's video
  /// through Ring's cloud and, when Ring revoked it, its sign-in (ADR
  /// 0061): owners and admins.
  _Section _camera(BuildContext context, {required bool manages}) {
    final l = context.l10n;
    final cubit = context.read<CameraSettingsCubit>();
    final groups = state.inGroups;
    final maker = camera.signInMaker;
    final name = cloudMakerName(maker);
    final section = _Section('camera');
    if (manages && maker != null && camera.status == CameraStatus.authFailed) {
      section.add(
        CsRow(
          key: const Key('cameraSettings.cloudSignIn'),
          icon: CsIcons.signIn,
          title: l.cloudVideoSignInAgain(name),
          onTap: () => unawaited(() async {
            final signed = await showCloudSignIn(
              context,
              cubit: cubit.cloudSignIn(),
              camera: camera,
            );
            if (signed == null || !context.mounted) return;
            cubit.cameraChanged(signed);
            CsToast.show(
              context,
              l.cloudVideoSignedIn,
              kind: CsToastKind.success,
            );
          }()),
        ),
      );
    }
    section
      ..add(
        CsRow(
          key: const Key('cameraSettings.name'),
          icon: CsIcons.videoCamera,
          title: l.commonName,
          value: camera.name,
          showChevron: manages,
          onTap: manages
              ? () => unawaited(renameCameraFlow(context, camera, cubit.rename))
              : null,
        ),
      )
      ..add(
        CsRow(
          key: const Key('cameraSettings.groups'),
          icon: CsIcons.folders,
          title: l.sharingGroups,
          value: switch (groups.length) {
            0 => l.camerasNoGroups,
            1 => groups.single.name,
            final n => l.camerasGroupCount(n),
          },
          showChevron: manages,
          onTap: manages
              ? () => unawaited(
                  pickCameraGroupsFlow(
                    context,
                    camera: camera,
                    groups: state.groups,
                    save: cubit.setGroups,
                    create: cubit.createGroup,
                  ),
                )
              : null,
        ),
      )
      // Any role: what this phone hears about from it.
      ..add(
        CsRow(
          key: const Key('cameraSettings.alerts'),
          icon: CsIcons.bell,
          title: l.alertsTitle,
          onTap: () => _push(context, AlertsPaths.camera(camera.id)),
        ),
      );
    if (manages && maker != null) {
      section.add(
        CsSwitchRow(
          key: const Key('cameraSettings.cloudVideo'),
          icon: CsIcons.cloud,
          title: l.cloudVideoTitle(name),
          // Video at home first (ADR 0082): the switch is the cloud's way
          // when the camera can't be reached there.
          subtitle: camera.capabilities.localVideo
              ? l.cloudVideoAway
              : l.cloudVideoLine(name),
          value: camera.cloudVideo == CloudVideo.on,
          onChanged: state.cloudBusy
              ? null
              : (on) => unawaited(() async {
                  final failure = await cubit.setCloudVideo(on: on);
                  if (failure != null && context.mounted) {
                    showFailure(context, failure);
                  }
                }()),
        ),
      );
    }
    return section;
  }

  /// To the hub (this phone in Phone only), to the cloud, to its own card.
  _Section _recording(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<CameraSettingsCubit>();
    final phone = phoneOnly();
    final cloud =
        GetIt.I.isRegistered<Env>() &&
        GetIt.I<Env>().accountsEnabled &&
        cubit.role == HubRole.owner &&
        !cubit.isDemo;
    // Phone only: a camera that can't upload itself needs a hub (ADR 0034).
    final needsHub = phone && !_caps.selfUpload;
    // The camera's card is set up in its own settings (Reolink, ADR 0033),
    // the needs-a-hub sheet's way too.
    final card = camera.brand == 'reolink' && _caps.sdCard;
    final s = _Section('recording', l.camerasRecordingSection)
      // Recording to the hub (ADR 0036): in Phone only, this phone, which
      // records only while the app runs.
      ..add(
        CsRow(
          key: const Key('cameraSettings.hubRecording'),
          icon: CsIcons.hardDrives,
          title: !phone
              ? l.hubRecordingTitle
              : PlatformCaps.current.desktop
              ? l.desktopHubRecordingTitle
              : l.hubRecordingTitlePhone,
          subtitle: phone
              ? l.hubRecordingPhoneNote
              : l.hubRecordingSettingsHint,
          value: switch (_summary(context).record) {
            final r? => recordValue(l, r),
            null => null,
          },
          onTap: () => _push(
            context,
            HubRecordingPaths.camera(camera.id),
            extra: camera.name,
          ),
        ),
      );
    // Any camera, through the hub; the owner's, with Camstead cloud.
    if (cloud) {
      s.add(
        CsRow(
          key: const Key('cameraSettings.cloud'),
          icon: CsIcons.cloudArrowUp,
          title: l.cloudRecordingTitle,
          subtitle: needsHub
              ? l.settingsHubOnlyBadge
              : (phone
                    ? l.cloudRecordingSelfUploading
                    : l.cloudRecordingSettingsHint),
          onTap: () => needsHub
              ? unawaited(
                  showNeedsHub(
                    context,
                    HubOnly.cloudRecording,
                    cameraId: camera.brand == 'reolink' ? camera.id : null,
                  ),
                )
              : _push(context, CloudRecordingPaths.camera(camera.id)),
        ),
      );
    }
    return s
      // The camera's own card, one page (2026-10-17): its state and space,
      // what the camera records to it, its week, when full, format.
      ..addIf(
        has: card || _caps.card,
        () => CsRow(
          key: const Key('cameraSettings.card'),
          icon: CsIcons.simCard,
          title: l.cardTitle,
          subtitle: l.cardHint,
          onTap: () => _push(context, CardPaths.card(camera.id)),
        ),
      )
      // Time lapse (ADR 0039): the hub keeps a keyframe per interval; a
      // battery camera has no stream to sample.
      ..addIf(
        has: !_caps.battery,
        () => CsRow(
          key: const Key('cameraSettings.timelapse'),
          icon: CsIcons.timer,
          title: l.timelapseTitle,
          subtitle: l.timelapseSettingsHint,
          onTap: () => _push(
            context,
            TimelapsePaths.camera(camera.id),
            extra: camera.name,
          ),
        ),
      );
  }

  /// What counts as a detection, and what's hidden from the picture: the
  /// camera's own, else the hub's (ADR 0112).
  _Section _detection(BuildContext context) {
    final l = context.l10n;
    final summary = _summary(context);
    final kinds = switch (summary.kinds) {
      final k? => kindsValue(l, k),
      null => null,
    };
    return _Section('detection', l.camerasDetectionSection)
      ..addIf(
        has: _caps.detectionSettings,
        counts: false,
        () => CsRow(
          key: const Key('cameraSettings.detection'),
          icon: CsIcons.scan,
          title: l.detectionTitle,
          subtitle: l.detectionHint,
          value: kinds,
          onTap: () => _push(context, DetectionPaths.detection(camera.id)),
        ),
      )
      ..addIf(
        has: _caps.privacyMasks,
        counts: false,
        () => CsRow(
          key: const Key('cameraSettings.masks'),
          icon: CsIcons.eyeSlash,
          title: l.detectionMasks,
          subtitle: l.detectionMasksHint,
          onTap: () => _push(context, DetectionPaths.masks(camera.id)),
        ),
      )
      // The hub's own (ADR 0112) where the camera has none.
      ..addIf(
        has: !_caps.detectionSettings,
        counts: false,
        () => CsRow(
          key: const Key('cameraSettings.hubMotion'),
          icon: CsIcons.scan,
          title: l.detectionHubTitle,
          subtitle: l.detectionHubHint,
          value: kinds,
          onTap: () => _push(context, DetectionPaths.hubMotion(camera.id)),
        ),
      )
      ..addIf(
        has: !_caps.privacyMasks,
        counts: false,
        () => CsRow(
          key: const Key('cameraSettings.hubPrivacy'),
          icon: CsIcons.eyeSlash,
          title: l.detectionHubMasks,
          subtitle: l.detectionHubMasksHint,
          onTap: () => _push(context, DetectionPaths.hubPrivacy(camera.id)),
        ),
      )
      // Heard by the hub in the camera's sound, any brand (ADR 0117), for
      // a camera with video. Never counted as missing: it's the hub's, not
      // something the camera lacks.
      ..rows.addAll([
        if (camera.streams.isNotEmpty)
          CsRow(
            key: const Key('cameraSettings.soundAlerts'),
            icon: CsIcons.speakerHigh,
            title: l.soundAlertsTitle,
            subtitle: l.soundAlertsHint,
            value: switch (summary.sound) {
              final on? => onOffValue(l, on: on),
              null => null,
            },
            onTap: () => _push(context, SoundAlertsPaths.settings(camera.id)),
          ),
        // Whether the hub's own AI looks at it (ADR 0113, 2026-12-05).
        if (camera.streams.isNotEmpty)
          CsRow(
            key: const Key('cameraSettings.hubAi'),
            icon: CsIcons.sparkle,
            title: l.localAiCameraTitle,
            subtitle: l.localAiCameraRowHint,
            onTap: () => _push(context, LocalAiPaths.camera(camera.id)),
          ),
      ]);
  }

  /// Its pan and tilt, siren and floodlight (2026-10-17): only what the
  /// camera has. Using them is in live view.
  _Section _controls(BuildContext context) {
    final l = context.l10n;
    final ptz = _caps.ptz;
    return _Section('controls', l.camerasControlsSection)
      // A camera that only turns has nothing to set: it's live view's.
      ..addIf(
        has:
            ptz != null &&
            (ptz.presets ||
                ptz.guard ||
                ptz.patrol ||
                ptz.tracking ||
                ptz.calibrate),
        () => CsRow(
          key: const Key('cameraSettings.ptz'),
          icon: CsIcons.arrowsOutCardinal,
          title: l.ptzTitle,
          subtitle: l.ptzHint,
          onTap: () => _push(context, PtzPaths.settings(camera.id)),
        ),
      )
      ..addIf(
        has: _caps.siren,
        () => CsRow(
          key: const Key('cameraSettings.siren'),
          icon: CsIcons.siren,
          title: l.sirenTitle,
          subtitle: l.sirenHint,
          value: switch (_summary(context).sirenAuto) {
            final on? => onOffValue(l, on: on),
            null => null,
          },
          onTap: () => _push(context, SirenPaths.settings(camera.id)),
        ),
      )
      ..addIf(
        has: _caps.lightSettings,
        () => CsRow(
          key: const Key('cameraSettings.light'),
          icon: CsIcons.lightbulb,
          title: l.lightTitle,
          subtitle: l.lightHint,
          onTap: () => _push(context, LightPaths.settings(camera.id)),
        ),
      )
      // ---- media and storage (2026-10-17): its sounds, and its picture
      // and video (the `display` section).
      ..addIf(
        has: _caps.sounds,
        () => CsRow(
          key: const Key('cameraSettings.sounds'),
          icon: CsIcons.speakerHigh,
          title: l.soundsTitle,
          subtitle: l.soundsHint,
          onTap: () => _push(context, SoundsPaths.sounds(camera.id)),
        ),
      )
      ..addIf(
        has: camera.brand == 'reolink',
        () => CsRow(
          key: const Key('cameraSettings.display'),
          icon: CsIcons.monitor,
          title: l.displayTitle,
          subtitle: l.displayHint,
          onTap: () =>
              _push(context, SettingsPaths.cameraSection(camera.id, 'display')),
        ),
      )
      // H.265 to H.264 (ADR 0051): the owner's, and only while the camera
      // sends H.265. Never counted as missing: most cameras have no need.
      ..rows.addAll([
        if (state.offersCodecSwitch &&
            context.read<CameraSettingsCubit>().role == HubRole.owner)
          CsRow(
            key: const Key('cameraSettings.codec'),
            icon: CsIcons.filmStrip,
            title: l.codecTitle,
            subtitle: l.codecH265Hint,
            trailing: state.codecBusy
                ? const SizedBox.square(
                    dimension: CsSpace.s16,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  )
                : null,
            onTap: state.codecBusy
                ? null
                : () => unawaited(_switchCodec(context)),
          ),
      ]);
  }

  /// Asks, then switches the camera to H.264.
  Future<void> _switchCodec(BuildContext context) async {
    final l = context.l10n;
    final cubit = context.read<CameraSettingsCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.codecSwitchTitle,
      helper: l.codecSwitchHelper,
      confirmLabel: l.codecSwitch,
      cancelLabel: l.commonCancel,
      destructive: false,
      confirmKey: const Key('cameraSettings.codec.confirm'),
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

  /// Email alerts and FTP uploads (features/email, features/ftp): the
  /// camera's own, or the hub's mail of its detections for a camera that
  /// can't. The hub's mail needs a hub in Phone only, and is the owner's.
  _Section _delivery(BuildContext context) {
    final l = context.l10n;
    final own = _caps.cameraEmail;
    // Nothing detected, nothing for the hub to mail.
    final byHub = !own && _caps.detections.isNotEmpty;
    final needsHub = byHub && phoneOnly();
    final ownerOnly =
        byHub &&
        !needsHub &&
        context.read<CameraSettingsCubit>().role != HubRole.owner;
    return _Section('delivery')
      ..addIf(
        has: own || byHub,
        () => CsRow(
          key: const Key('cameraSettings.email'),
          icon: CsIcons.envelopeSimple,
          title: l.emailTitle,
          subtitle: switch (()) {
            _ when own => l.emailHint,
            _ when needsHub => l.settingsHubOnlyBadge,
            _ when ownerOnly => l.emailHubOwnerHint,
            _ => l.emailHubHint,
          },
          showChevron: !ownerOnly,
          onTap: ownerOnly
              ? null
              : () => needsHub
                    ? unawaited(showNeedsHub(context, HubOnly.email))
                    : _push(
                        context,
                        EmailPaths.camera(camera.id),
                        extra: camera,
                      ),
        ),
      )
      ..addIf(
        has: _caps.cameraFtp,
        () => CsRow(
          key: const Key('cameraSettings.ftp'),
          icon: CsIcons.uploadSimple,
          title: l.ftpTitle,
          subtitle: l.ftpHint,
          onTap: () => _push(context, FtpPaths.camera(camera.id)),
        ),
      );
  }

  /// The camera's own settings (sound, picture, network…), on their own
  /// page so this one stays short.
  _Section _advanced(BuildContext context) {
    // Email alerts and FTP uploads are for few: they close this section.
    final delivery = _delivery(context);
    return _advancedRows(context)
      ..rows.addAll(delivery.rows)
      ..missing += delivery.missing;
  }

  _Section _advancedRows(BuildContext context) {
    final l = context.l10n;
    final admin = _caps.admin;
    return _Section('advanced', l.camerasAdvancedSection)
      ..addIf(
        has: camera.brand == 'reolink',
        () => CsRow(
          key: const Key('cameraSettings.onCamera'),
          icon: CsIcons.slidersHorizontal,
          title: l.camerasOnTheCamera,
          subtitle: l.camerasOnTheCameraHint,
          onTap: () => _push(context, SettingsPaths.cameraControls(camera.id)),
        ),
      )
      // The camera's own rules, made in its maker's app (ADR 0042).
      ..addIf(
        has: _caps.cameraRules,
        () => CsRow(
          key: const Key('cameraSettings.cameraRules'),
          icon: CsIcons.flowArrow,
          title: l.cameraRulesTitle,
          subtitle: l.cameraRulesHint,
          onTap: () => _push(context, CameraRulesPaths.rules(camera.id)),
        ),
      )
      // Camera administration and network (2026-10-17, ADR 0041).
      ..addIf(
        has: admin.users,
        () => CsRow(
          key: const Key('cameraSettings.users'),
          icon: CsIcons.users,
          title: l.adminUsersTitle,
          subtitle: l.adminUsersHint,
          onTap: () => _push(context, AdminPaths.users(camera.id)),
        ),
      )
      ..addIf(
        has: admin.time,
        () => CsRow(
          key: const Key('cameraSettings.time'),
          icon: CsIcons.clock,
          title: l.adminTimeTitle,
          subtitle: l.adminTimeHint,
          onTap: () => _push(context, AdminPaths.time(camera.id)),
        ),
      )
      ..addIf(
        has: admin.firmware,
        () => CsRow(
          key: const Key('cameraSettings.firmware'),
          icon: CsIcons.cpu,
          title: l.adminFirmwareTitle,
          subtitle: l.adminFirmwareHint,
          onTap: () => _push(context, AdminPaths.firmware(camera.id)),
        ),
      )
      ..addIf(
        has: admin.network,
        () => CsRow(
          key: const Key('cameraSettings.network'),
          icon: CsIcons.network,
          title: l.adminNetworkTitle,
          subtitle: l.adminNetworkHint,
          onTap: () =>
              _push(context, AdminPaths.network(camera.id), extra: admin),
        ),
      )
      // The camera's Wi-Fi (ADR 0045): under Network, or here when the
      // camera has no Network page. Never counted as missing: a camera
      // with a Network page has it there.
      ..rows.addAll([
        if (admin.wifi && !admin.network)
          CsRow(
            key: const Key('cameraSettings.wifi'),
            icon: CsIcons.wifiHigh,
            title: l.cameraWifiTitle,
            subtitle: l.cameraWifiHint,
            onTap: () => _push(context, CameraWifiPaths.wifi(camera.id)),
          ),
      ])
      ..addIf(
        has: admin.restart || admin.factoryReset,
        () => CsRow(
          key: const Key('cameraSettings.restart'),
          icon: CsIcons.power,
          title: l.adminRestartTitle,
          subtitle: l.adminRestartHint,
          onTap: () =>
              _push(context, AdminPaths.restart(camera.id), extra: admin),
        ),
      );
  }
}

/// The camera at the top of its settings (2026-12-04): its
/// picture, its name and where it is (its groups).
class _Hero extends StatelessWidget {
  const _Hero({required this.camera, required this.state});
  final Camera camera;
  final CameraSettingsState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final groups = state.inGroups;
    return Column(
      key: const Key('cameraSettings.hero'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ClipRRect(
          borderRadius: t.radii.cardBr,
          child: AspectRatio(
            aspectRatio: 16 / 9,
            // No shimmer while it's read: a calm placeholder, then the
            // picture fades in.
            child: AnimatedSwitcher(
              duration: CsMotion.of(context, CsMotion.slow),
              child: state.picture == null && camera.isOnline
                  ? ColoredBox(
                      key: const ValueKey('none'),
                      color: t.colors.surface,
                      child: Center(
                        child: Icon(
                          CsIcons.videoCamera,
                          size: CsSpace.s32,
                          color: t.colors.inkMuted,
                        ),
                      ),
                    )
                  : CameraPicture(
                      key: const ValueKey('picture'),
                      camera: camera,
                      bytes: state.picture,
                    ),
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        Semantics(
          header: true,
          child: Text(
            camera.name,
            key: const Key('cameraSettings.heroName'),
            style: t.text.title,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
          ),
        ),
        const SizedBox(height: CsSpace.s2),
        Row(
          children: [
            Icon(CsIcons.folders, size: CsSpace.s16, color: t.colors.inkMuted),
            const SizedBox(width: CsSpace.s6),
            Expanded(
              child: Text(
                groups.isEmpty
                    ? l.camerasNoGroups
                    : groups.map((g) => g.name).join(', '),
                key: const Key('cameraSettings.heroRoom'),
                style: t.text.caption,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
              ),
            ),
          ],
        ),
      ],
    );
  }
}
