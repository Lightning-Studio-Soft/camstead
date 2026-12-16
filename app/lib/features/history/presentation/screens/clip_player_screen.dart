import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/gallery/save_outcome_toast.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/history/data/clip_thumbs.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_pick.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:camstead/features/history/presentation/widgets/clip_controls.dart';
import 'package:camstead/features/history/presentation/widgets/clip_fullscreen.dart';
import 'package:camstead/features/history/presentation/widgets/trim_sheet.dart';
import 'package:camstead/features/live/presentation/live_layout.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';
import 'package:video_player/video_player.dart';

class ClipPlayerScreen extends StatelessWidget {
  const ClipPlayerScreen({required this.args, super.key});
  final ClipRouteArgs args;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<ClipPlayerCubit>(param1: hub, param2: args.clip);
        unawaited(cubit.start());
        return cubit;
      },
      child: ClipPlayerView(hub: hub, cameraName: args.cameraName),
    ),
  );
}

/// One clip: the video (flown in from its card), a scrubber with play,
/// pause and 1×/2×, then Save, Rename, Trim (not viewers or guests), Share
/// and Delete (owners and admins).
class ClipPlayerView extends StatefulWidget {
  const ClipPlayerView({
    required this.hub,
    this.cameraName,
    this.autoplay = true,
    super.key,
  });
  final HubRepository hub;
  final String? cameraName;

  /// Start playing once the video is ready.
  final bool autoplay;

  @override
  State<ClipPlayerView> createState() => _ClipPlayerViewState();
}

class _ClipPlayerViewState extends State<ClipPlayerView> {
  VideoPlayerController? _video;
  ClipSource? _source;
  var _videoFailed = false;

  /// The camera's privacy zones (ADR 0112), drawn over the clip.
  var _zones = const <MaskArea>[];

  /// The clip's part of the video (a demo clip is a window of its asset).
  var _startMs = 0;
  int? _endMs;

  ClipPlayerCubit get _cubit => context.read<ClipPlayerCubit>();

  @override
  void initState() {
    super.initState();
    final s = _cubit.state.source;
    if (s != null) unawaited(_attach(s));
    unawaited(_loadZones());
  }

  @override
  void dispose() {
    final v = _video;
    _video = null;
    v?.removeListener(_watchEnd);
    // The page went from under its full screen: that goes too, and lets go
    // of the player first.
    if (_full case final full? when full.isActive) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (full.isActive) full.navigator?.removeRoute(full);
        unawaited(v?.dispose());
      });
    } else {
      unawaited(v?.dispose());
    }
    super.dispose();
  }

  Route<void>? _full;

  /// The video alone over the whole window, on the same player; a phone
  /// turns to landscape for it, as live view does (ADR 0108, 0122).
  Future<void> _fullscreen() async {
    final video = _video;
    if (video == null || _full != null) return;
    final system = CsFullScreen();
    final full = _full = PageRouteBuilder<void>(
      opaque: false,
      transitionDuration: CsMotion.of(context, CsMotion.base),
      reverseTransitionDuration: CsMotion.of(context, CsMotion.fast),
      pageBuilder: (_, _, _) => BlocProvider.value(
        value: _cubit,
        child: ClipFullscreen(
          video: video,
          privacyZones: _zones,
          bindings: _keys(),
          transport: (_) => BlocBuilder<ClipPlayerCubit, ClipPlayerState>(
            builder: (_, s) => _transport(s, onVideo: true),
          ),
        ),
      ),
      transitionsBuilder: (_, a, _, child) =>
          FadeTransition(opacity: a, child: child),
    );
    unawaited(system.enter(context, turn: CsPane.maybeOf(context) == null));
    await Navigator.of(context, rootNavigator: true).push(full);
    _full = null;
    await system.leave();
  }

  ClipTransport _transport(ClipPlayerState s, {bool onVideo = false}) =>
      ClipTransport(
        video: _video,
        startMs: _startMs,
        lengthMs: _lengthMs ?? s.clip.durationMs,
        speed: s.speed,
        atEnd: _atEnd,
        onToggle: _toggle,
        onSeek: _seek,
        onSpeed: _setSpeed,
        onVideo: onVideo,
      );

  Future<void> _loadZones() async {
    final r = await widget.hub.camera(_cubit.state.clip.cameraId);
    final zones = r.valueOrNull?.privacyZones;
    if (!mounted || zones == null || zones.isEmpty) return;
    setState(() => _zones = zones);
  }

  int? get _lengthMs {
    final v = _video;
    if (v == null || !v.value.isInitialized) return null;
    return (_endMs ?? v.value.duration.inMilliseconds) - _startMs;
  }

  Future<void> _attach(ClipSource source) async {
    final old = _video;
    old?.removeListener(_watchEnd);
    final c = switch (source) {
      ClipFile(:final path) => VideoPlayerController.file(File(path)),
      ClipAsset(:final asset) => VideoPlayerController.asset(asset),
    };
    setState(() {
      _video = null;
      _source = source;
      _videoFailed = false;
      _startMs = source is ClipAsset ? source.startMs : 0;
      _endMs = source is ClipAsset ? source.endMs : null;
    });
    unawaited(old?.dispose());
    try {
      await c.initialize();
      if (!mounted || _source != source) {
        await c.dispose();
        return;
      }
      if (_startMs > 0) await c.seekTo(Duration(milliseconds: _startMs));
      await c.setPlaybackSpeed(_cubit.state.speed);
      c.addListener(_watchEnd);
      setState(() => _video = c);
      if (widget.autoplay) await c.play();
    } on Object catch (e) {
      Log.w('clip', 'could not open the video', e);
      await c.dispose();
      if (mounted && _source == source) setState(() => _videoFailed = true);
    }
  }

  /// A window ends before the video does: stop there.
  void _watchEnd() {
    final c = _video;
    final end = _endMs;
    if (c == null || end == null || !c.value.isPlaying) return;
    if (c.value.position.inMilliseconds >= end) {
      unawaited(c.pause());
      unawaited(c.seekTo(Duration(milliseconds: end)));
    }
  }

  bool _atEnd(VideoPlayerValue v) {
    final length = _lengthMs;
    if (length == null) return false;
    return v.position.inMilliseconds - _startMs >= length - 80;
  }

  void _toggle() {
    final c = _video;
    if (c == null) return;
    CsHaptics.selection();
    if (c.value.isPlaying) {
      unawaited(c.pause());
    } else if (_atEnd(c.value)) {
      unawaited(
        c.seekTo(Duration(milliseconds: _startMs)).then((_) => c.play()),
      );
    } else {
      unawaited(c.play());
    }
  }

  void _seek(int ms) {
    final c = _video;
    final length = _lengthMs;
    if (c == null || length == null) return;
    unawaited(c.seekTo(Duration(milliseconds: _startMs + ms.clamp(0, length))));
  }

  void _setSpeed(double speed) {
    CsHaptics.selection();
    _cubit.setSpeed(speed);
    unawaited(_video?.setPlaybackSpeed(speed));
  }

  Future<void> _saveToGallery() async {
    final outcome = await _cubit.saveToGallery();
    if (outcome != null && mounted) showSaveOutcome(context, outcome);
  }

  Future<void> _rename() async {
    final l = context.l10n;
    final title = await showCsTextSheet(
      context,
      title: l.historyRenameTitle,
      label: l.historyRenameLabel,
      actionLabel: l.commonSave,
      initial: _cubit.state.clip.title ?? '',
      maxLength: ClipPlayerCubit.maxTitle,
      capitalization: TextCapitalization.sentences,
      fieldKey: const Key('clip.renameField'),
      actionKey: const Key('clip.renameSave'),
    );
    if (title != null) await _cubit.rename(title);
  }

  Future<void> _trim() async {
    final l = context.l10n;
    final clip = _cubit.state.clip;
    final c = _video;
    final wasPlaying = c?.value.isPlaying ?? false;
    await c?.pause();
    if (!mounted) return;
    final choice = await showCsSheet<TrimChoice>(
      context,
      title: l.historyTrimTitle,
      scrollable: true,
      builder: (_) => TrimSheet(
        durationMs: math.min(_lengthMs ?? clip.durationMs, clip.durationMs),
        controller: c,
        offsetMs: _startMs,
        thumbnail: GetIt.I<ClipThumbs>().peek(widget.hub.hubId, clip.id),
        privacyZones: _zones,
      ),
    );
    if (choice == null) {
      if (wasPlaying) await c?.play();
      return;
    }
    await _cubit.trim(
      startMs: choice.startMs,
      endMs: choice.endMs,
      saveAsNew: choice.saveAsNew,
    );
  }

  Future<void> _delete() async {
    final l = context.l10n;
    final ok = await showCsConfirm(
      context,
      title: l.historyDeleteTitle,
      helper: l.historyDeleteHelper,
      confirmLabel: l.historyDelete,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('clip.confirmDelete'),
    );
    if (ok) await _cubit.delete();
  }

  void _onEffect(BuildContext context, ClipPlayerState s) {
    final l = context.l10n;
    switch (s.effect) {
      case ClipEffect.saved:
        CsHaptics.medium();
        CsToast.show(
          context,
          l.historySavedToast,
          kind: CsToastKind.success,
          icon: CsIconsFill.bookmarkSimple,
        );
      case ClipEffect.unsaved:
        CsToast.show(context, l.historyUnsavedToast);
      case ClipEffect.renamed:
        CsToast.show(context, l.historyRenamedToast, kind: CsToastKind.success);
      case ClipEffect.trimmed:
        final made = s.trimmed;
        if (made == null) return;
        final length = clipDurationLabel(made.durationMs);
        if (made.id == s.clip.id) {
          CsToast.show(
            context,
            l.historyTrimmedReplace(length),
            kind: CsToastKind.success,
            icon: CsIconsFill.scissors,
          );
        } else {
          CsToast.show(
            context,
            l.historyTrimmedNew(length),
            kind: CsToastKind.success,
            icon: CsIconsFill.scissors,
            actionLabel: l.historyOpen,
            actionKey: const Key('clip.openTrimmed'),
            onAction: () {
              final args = ClipRouteArgs(
                clip: made,
                cameraName: widget.cameraName,
              );
              // Beside History's list: the new clip opens there.
              final pick = CsPane.maybeOf(context) == null
                  ? null
                  : context.read<HistoryPick?>();
              if (pick != null) {
                pick.select(args);
              } else {
                context.pushReplacement(AppRoutes.clip(made.id), extra: args);
              }
            },
          );
        }
      case ClipEffect.deleted:
        CsToast.show(context, l.historyDeletedToast, icon: CsIconsFill.trash);
        closePage(context, true);
      case ClipEffect.cameraRemoved:
        CsToast.show(
          context,
          l.settingsCameraRemoved,
          kind: CsToastKind.success,
        );
        closePage(context, true);
      case ClipEffect.failed:
        showFailure(context, s.failure);
      case null:
        break;
    }
  }

  @override
  Widget build(BuildContext context) {
    // Viewers and guests watch and share; they don't keep, rename or trim.
    final edits = _cubit.role.controls;
    return MultiBlocListener(
      listeners: [
        BlocListener<ClipPlayerCubit, ClipPlayerState>(
          listenWhen: (a, b) => a.source != b.source && b.source != null,
          listener: (context, s) => unawaited(_attach(s.source!)),
        ),
        BlocListener<ClipPlayerCubit, ClipPlayerState>(
          listenWhen: (a, b) => a.effectId != b.effectId,
          listener: _onEffect,
        ),
      ],
      child: BlocBuilder<ClipPlayerCubit, ClipPlayerState>(
        builder: (context, s) {
          final clip = s.clip;
          final video = _video;
          final canEdit = !s.busy && !clip.recording;
          return CsPageKeys(
            bindings: {
              ..._keys(),
              const SingleActivator(LogicalKeyboardKey.keyF): () =>
                  unawaited(_fullscreen()),
            },
            child: _page(context, s, clip, video, canEdit, edits),
          );
        },
      ),
    );
  }

  /// Space plays or pauses, ← and → go 5 s back or on (ADR 0108).
  Map<ShortcutActivator, VoidCallback> _keys() {
    void by(int ms) {
      final v = _video;
      if (v == null || !v.value.isInitialized) return;
      _seek(v.value.position.inMilliseconds - _startMs + ms);
    }

    return {
      const SingleActivator(LogicalKeyboardKey.space): _toggle,
      const SingleActivator(LogicalKeyboardKey.arrowLeft): () => by(-5000),
      const SingleActivator(LogicalKeyboardKey.arrowRight): () => by(5000),
    };
  }

  /// A phone on its side (ADR 0122): the whole picture and its transport
  /// on the screen at once, the buttons and details beside them, or under
  /// them where there's no room beside (the Duo closed).
  Widget _short(Widget stage, Widget transport, List<Widget> details) =>
      SafeArea(
        bottom: false,
        child: LayoutBuilder(
          builder: (context, box) {
            final player = Padding(
              // The times stay clear of the home indicator.
              padding: EdgeInsets.only(
                bottom: MediaQuery.paddingOf(context).bottom,
              ),
              child: Column(
                children: [
                  Expanded(child: Center(child: stage)),
                  const SizedBox(height: CsSpace.s8),
                  transport,
                ],
              ),
            );
            final column = LiveLayout.shortColumn(box.maxWidth);
            if (column == null) {
              return ListView(
                key: const Key('clip.list'),
                padding: const EdgeInsets.symmetric(horizontal: CsSpace.s12),
                children: [
                  SizedBox(height: box.maxHeight, child: player),
                  const SizedBox(height: CsSpace.s20),
                  ...details,
                  const SizedBox(height: CsSpace.s32),
                ],
              );
            }
            return Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Expanded(
                  child: Padding(
                    padding: const EdgeInsetsDirectional.only(
                      start: CsSpace.s12,
                    ),
                    child: player,
                  ),
                ),
                SizedBox(
                  width: column,
                  child: CsLayout.area(
                    context,
                    BoxConstraints.tightFor(width: column),
                    ListView(
                      key: const Key('clip.list'),
                      padding: const EdgeInsets.fromLTRB(
                        CsSpace.s12,
                        0,
                        CsSpace.s12,
                        CsSpace.s32,
                      ),
                      children: details,
                    ),
                    removeStart: true,
                    removeEnd: true,
                  ),
                ),
              ],
            );
          },
        ),
      );

  Widget _page(
    BuildContext context,
    ClipPlayerState s,
    HubClip clip,
    VideoPlayerController? video,
    bool canEdit,
    bool edits,
  ) {
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final when = clip.startedAt.toLocal();
    final owner = _cubit.role.manages;
    final short = CsLayout.windowSize(context).height < CsLayout.compactHeight;
    final stage = ClipStage(
      hub: widget.hub,
      clip: clip,
      video: video,
      load: _videoFailed ? ClipLoad.failed : s.load,
      progress: s.progress,
      atEnd: _atEnd,
      privacyZones: _zones,
      onTap: _toggle,
      onFullscreen: () => unawaited(_fullscreen()),
      onRetry: () {
        final src = _source;
        if (s.load == ClipLoad.ready && src != null) {
          unawaited(_attach(src));
        } else {
          unawaited(_cubit.retry());
        }
      },
    );
    final transport = _transport(s);
    final details = <Widget>[
      ClipActionsBar(
        children: [
          if (edits)
            ClipActionButton(
              key: const Key('clip.save'),
              icon: clip.kept
                  ? CsIconsFill.bookmarkSimple
                  : CsIcons.bookmarkSimple,
              label: clip.kept ? l.historySaved : l.historySave,
              active: clip.kept,
              loading: s.pending == ClipAction.save,
              onTap: s.busy ? null : () => unawaited(_cubit.toggleSaved()),
            ),
          if (edits)
            ClipActionButton(
              key: const Key('clip.rename'),
              icon: CsIcons.pencilSimple,
              label: l.historyRename,
              loading: s.pending == ClipAction.rename,
              onTap: s.busy ? null : () => unawaited(_rename()),
            ),
          if (edits)
            ClipActionButton(
              key: const Key('clip.trim'),
              icon: CsIcons.scissors,
              label: l.historyTrim,
              loading: s.pending == ClipAction.trim,
              onTap: canEdit && video != null ? () => unawaited(_trim()) : null,
            ),
          // A computer saves with Save as (ADR 0109).
          if (PlatformCaps.current.shareSheet)
            ClipActionButton(
              key: const Key('clip.share'),
              icon: CsIcons.shareNetwork,
              label: l.historyShare,
              onTap: s.source == null ? null : () => unawaited(_cubit.share()),
            ),
          // To Photos or the gallery (2026-10-17).
          ClipActionButton(
            key: const Key('clip.download'),
            icon: CsIcons.downloadSimple,
            label: l.mediaSaveDownload,
            loading: s.pending == ClipAction.download,
            onTap: s.source == null || s.busy
                ? null
                : () => unawaited(_saveToGallery()),
          ),
          if (owner)
            ClipActionButton(
              key: const Key('clip.delete'),
              icon: CsIcons.trash,
              label: l.historyDelete,
              destructive: true,
              loading: s.pending == ClipAction.delete,
              onTap: s.busy ? null : () => unawaited(_delete()),
            ),
        ],
      ),
      const SizedBox(height: CsSpace.s20),
      CsGroup(
        children: [
          CsRow(
            // A time lapse (ADR 0039) has its own icon.
            icon: clip.timelapse
                ? CsIconsFill.timer
                : clip.manual
                ? CsIconsFill.record
                : detectionIcon(clip.kinds.firstOrNull ?? Detection.motion),
            title: clipKindsLabel(l, clip),
            trailing: clip.recording
                ? RecordingChip(label: l.historyRecording)
                : null,
          ),
          CsRow(
            icon: CsIconsFill.videoCamera,
            title: l.historyCamera,
            value: widget.cameraName,
          ),
          CsRow(
            icon: CsIconsFill.clock,
            title: DateFormat.MMMEd(locale).format(when),
            value: DateFormat.jms(locale).format(when),
          ),
          CsRow(
            icon: CsIconsFill.timer,
            title: l.historyLength,
            value: clipDurationLabel(clip.durationMs),
          ),
          CsRow(
            icon: CsIconsFill.hardDrives,
            title: l.historySize,
            value: formatBytes(clip.sizeBytes),
          ),
          CsRow(
            key: const Key('clip.keeps'),
            icon: CsIconsFill.calendarCheck,
            title: l.historyKeeps,
            value: clip.kept || clip.expiresAt == null
                ? l.eventsKeptForever
                : l.eventsExpires(
                    DateFormat.MMMd(locale).format(clip.expiresAt!.toLocal()),
                  ),
          ),
        ],
      ),
    ];
    return Scaffold(
      appBar: CsAppBar(
        // Beside History's list: close it, not back.
        leading: CsPane.maybeOf(context) == null
            ? null
            : IconButton(
                key: const Key('clip.close'),
                tooltip: l.commonClose,
                icon: const Icon(CsIcons.x),
                onPressed: () => closePage(context),
              ),
        title: AnimatedSwitcher(
          duration: CsMotion.of(context, CsMotion.base),
          child: Text(
            clipTitle(l, clip, camera: widget.cameraName),
            key: ValueKey(clipTitle(l, clip, camera: widget.cameraName)),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
        ),
      ),
      body: short
          ? _short(stage, transport, details)
          : ListView(
              key: const Key('clip.list'),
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
                stage,
                const SizedBox(height: CsSpace.s12),
                transport,
                const SizedBox(height: CsSpace.s20),
                ...details,
              ],
            ),
    );
  }
}
