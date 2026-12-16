import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/history/data/clip_thumbs.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// Hero tag for a clip's thumbnail (card → player).
String clipHeroTag(String clipId) => 'clip.$clipId';

/// The clip's name: the title the user gave it, what was seen as a
/// sentence ("Someone at Front Door", with [camera]), or that someone
/// pressed Record.
String clipTitle(AppLocalizations l, HubClip clip, {String? camera}) {
  final title = clip.title;
  if (title != null && title.isNotEmpty) return title;
  if (clip.timelapse || clip.manual || clip.continuous) {
    return clipKindsLabel(l, clip);
  }
  return kindSentence(l, null, leadKind(clip.kinds), camera);
}

/// What the clip shows: its detections, or "Manual recording".
String clipKindsLabel(AppLocalizations l, HubClip clip) {
  // A time lapse (ADR 0039).
  if (clip.timelapse) return l.timelapseClip;
  if (clip.manual) return l.historyManualRecording;
  // A saved minute of 24/7 video (ADR 0036).
  if (clip.continuous) return l.historyContinuous;
  if (clip.kinds.isEmpty) return l.kindMotion;
  return joinDot([for (final k in clip.kinds) kindLabel(l, k)]);
}

/// A clip in History: thumbnail with its length, what was seen, the camera
/// and time, a title if set, a Saved mark, a pulsing chip while recording.
class ClipCard extends StatelessWidget {
  const ClipCard({
    required this.hub,
    required this.clip,
    required this.cameraName,
    required this.onTap,
    this.selected = false,
    this.caption,
    super.key,
  });

  final HubRepository hub;
  final HubClip clip;
  final String? cameraName;
  final VoidCallback onTap;

  /// What happened, in a line: its events' caption, Cloud AI's over the
  /// hub's own (contracts/ai.md).
  final String? caption;

  /// Open beside the list (two panes, ADR 0108): ringed in the primary.
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final title = clipTitle(l, clip, camera: cameraName);
    // The sentence names the camera; a title or Record doesn't.
    final named = title != clipTitle(l, clip);
    final when = clockTime(clip.startedAt, locale);
    return CsPressable(
      key: Key('clip.${clip.id}'),
      onTap: onTap,
      pressedScale: 0.98,
      semanticsLabel: joinDot([
        title,
        ?caption,
        if (!named) ?cameraName,
        when,
        clipDurationLabel(clip.durationMs),
        if (clip.kept) l.historySaved,
      ]),
      child: ExcludeSemantics(
        child: Container(
          clipBehavior: Clip.antiAlias,
          decoration: BoxDecoration(
            color: c.surfaceRaised,
            borderRadius: t.radii.cardBr,
            boxShadow: t.shadowSoft,
            border: t.isDark
                ? Border.all(color: c.line.withValues(alpha: 0.7))
                : null,
          ),
          foregroundDecoration: selected
              ? BoxDecoration(
                  borderRadius: t.radii.cardBr,
                  border: Border.all(color: c.primary, width: 3),
                )
              : null,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              AspectRatio(
                aspectRatio: 16 / 9,
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    Hero(
                      tag: clipHeroTag(clip.id),
                      child: ClipThumb(hub: hub, clip: clip),
                    ),
                    DecoratedBox(
                      decoration: BoxDecoration(gradient: t.pictureScrim),
                    ),
                    PositionedDirectional(
                      top: CsSpace.s8,
                      start: CsSpace.s8,
                      end: CsSpace.s48,
                      child: Wrap(
                        spacing: CsSpace.s4,
                        runSpacing: CsSpace.s4,
                        children: [
                          if (clip.recording)
                            RecordingChip(label: l.historyRecording),
                          for (final k in clip.kinds)
                            CsActivityBadge(
                              kind: k,
                              label: kindLabel(l, k),
                              compact: true,
                            ),
                        ],
                      ),
                    ),
                    if (clip.kept)
                      PositionedDirectional(
                        top: CsSpace.s8,
                        end: CsSpace.s8,
                        child: CsPop(
                          key: const ValueKey('saved'),
                          child: Container(
                            padding: const EdgeInsets.all(CsSpace.s6),
                            decoration: BoxDecoration(
                              color: c.primary,
                              shape: BoxShape.circle,
                            ),
                            child: Icon(
                              CsIconsFill.bookmarkSimple,
                              size: 14,
                              color: c.onPrimary,
                            ),
                          ),
                        ),
                      ),
                    PositionedDirectional(
                      end: CsSpace.s8,
                      bottom: CsSpace.s8,
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: CsSpace.s8,
                          vertical: CsSpace.s2,
                        ),
                        decoration: BoxDecoration(
                          color: c.scrim.withValues(alpha: 0.6),
                          borderRadius: t.radii.pillBr,
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(CsIconsFill.play, size: 11, color: c.onScrim),
                            const SizedBox(width: CsSpace.s4),
                            Text(
                              clipDurationLabel(clip.durationMs),
                              style: t.text.caption.copyWith(color: c.onScrim),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(
                  CsSpace.s12,
                  CsSpace.s8,
                  CsSpace.s12,
                  CsSpace.s12,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.text.itemTitle,
                    ),
                    // What happened, in a line (ADR 0113, ADR 0116).
                    if (caption case final caption?) ...[
                      const SizedBox(height: CsSpace.s2),
                      Text(
                        caption,
                        key: Key('clip.${clip.id}.caption'),
                        style: t.text.caption.copyWith(color: c.ink),
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ],
                    const SizedBox(height: CsSpace.s2),
                    Text(
                      joinDot([if (!named) ?cameraName, when]),
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: t.text.caption,
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// A clip's thumbnail: shimmer, then the picture fading in; a calm
/// placeholder when there is none.
class ClipThumb extends StatefulWidget {
  const ClipThumb({required this.hub, required this.clip, super.key});
  final HubRepository hub;
  final HubClip clip;

  @override
  State<ClipThumb> createState() => _ClipThumbState();
}

class _ClipThumbState extends State<ClipThumb> {
  Uint8List? _bytes;
  var _done = false;

  ClipThumbs get _thumbs => GetIt.I<ClipThumbs>();

  @override
  void initState() {
    super.initState();
    _start();
  }

  void _start() {
    _bytes = _thumbs.peek(widget.hub.hubId, widget.clip.id);
    _done = _bytes != null || !widget.clip.hasThumbnail;
    if (!_done) unawaited(_load());
  }

  @override
  void didUpdateWidget(covariant ClipThumb old) {
    super.didUpdateWidget(old);
    // Another clip in this place, or one still recording whose first event
    // now has a picture (the hub sends it as the clip's thumbnail until the
    // clip ends; contracts/hub-api.md): load it.
    final clip = widget.clip;
    final appeared = clip.hasThumbnail && !old.clip.hasThumbnail;
    if (clip.id != old.clip.id || (appeared && _bytes == null)) {
      _start();
    }
  }

  Future<void> _load() async {
    final id = widget.clip.id;
    final b = await _thumbs.load(widget.hub, id);
    if (!mounted || id != widget.clip.id) return;
    setState(() {
      _bytes = b;
      _done = true;
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final b = _bytes;
    final Widget child;
    if (b != null) {
      child = Image.memory(
        b,
        key: const ValueKey('img'),
        fit: BoxFit.cover,
        gaplessPlayback: true,
        excludeFromSemantics: true,
        cacheWidth: 720,
      );
    } else if (_done) {
      child = ColoredBox(
        key: const ValueKey('none'),
        color: t.colors.surface,
        child: Center(
          child: Icon(CsIcons.filmStrip, size: 28, color: t.colors.inkMuted),
        ),
      );
    } else {
      child = CsShimmer(
        key: const ValueKey('loading'),
        child: ColoredBox(color: t.colors.surface),
      );
    }
    return AnimatedSwitcher(
      duration: CsMotion.of(context, CsMotion.base),
      layoutBuilder: (current, previous) =>
          Stack(fit: StackFit.expand, children: [...previous, ?current]),
      child: child,
    );
  }
}

/// "Recording" with a pulsing dot, while a clip is still growing.
class RecordingChip extends StatelessWidget {
  const RecordingChip({required this.label, super.key});
  final String label;

  @override
  Widget build(BuildContext context) => CsLiveBadge(label: label);
}

/// What the hub keeps (top of Saved).
class StorageCard extends StatelessWidget {
  const StorageCard({required this.storage, super.key});
  final Storage storage;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final used = storage.diskTotalBytes - storage.diskFreeBytes;
    final share = storage.diskTotalBytes == 0
        ? 0.0
        : (used / storage.diskTotalBytes).clamp(0.0, 1.0);
    return CsCard(
      key: const Key('history.storage'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(CsIconsFill.hardDrives, color: t.colors.primary, size: 20),
              const SizedBox(width: CsSpace.s8),
              Expanded(
                child: Text(
                  l.historyStorageSaved(
                    storage.keptCount,
                    formatBytes(storage.keptBytes),
                  ),
                  style: t.text.label,
                ),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s12),
          ClipRRect(
            borderRadius: t.radii.pillBr,
            child: LinearProgressIndicator(value: share, minHeight: 6),
          ),
          const SizedBox(height: CsSpace.s8),
          Text(
            (!phoneOnlyActive()
                ? l.historyStorageFree
                : onThisComputer()
                ? l.desktopStorageFree
                : l.historyStorageFreePhone)(
              formatBytes(storage.diskFreeBytes),
            ),
            style: t.text.caption,
          ),
          Text(
            l.historyStorageRule(storage.retentionDays),
            style: t.text.caption,
          ),
        ],
      ),
    );
  }
}
