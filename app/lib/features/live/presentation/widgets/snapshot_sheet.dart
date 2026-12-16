import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/gallery/save_outcome_toast.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// The still just taken, to download to the gallery or share.
Future<void> showSnapshotSheet(
  BuildContext context, {
  required Uint8List jpeg,
  required Future<SaveOutcome> Function() onSave,
  required Future<void> Function() onShare,
}) => showCsSheet<void>(
  context,
  title: context.l10n.liveSnapshot,
  scrollable: true,
  builder: (_) => SnapshotSheet(jpeg: jpeg, onSave: onSave, onShare: onShare),
);

class SnapshotSheet extends StatefulWidget {
  const SnapshotSheet({
    required this.jpeg,
    required this.onSave,
    required this.onShare,
    super.key,
  });

  final Uint8List jpeg;
  final Future<SaveOutcome> Function() onSave;
  final Future<void> Function() onShare;

  @override
  State<SnapshotSheet> createState() => _SnapshotSheetState();
}

class _SnapshotSheetState extends State<SnapshotSheet> {
  var _saving = false;

  Future<void> _save() async {
    setState(() => _saving = true);
    final outcome = await widget.onSave();
    if (!mounted) return;
    setState(() => _saving = false);
    showSaveOutcome(context, outcome);
    if (outcome == SaveOutcome.saved) Navigator.of(context).pop();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final save = CsButton.secondary(
      key: const Key('snapshot.download'),
      label: l.mediaSaveDownload,
      icon: CsIconsBold.downloadSimple,
      loading: _saving,
      onPressed: _saving ? null : () => unawaited(_save()),
    );
    final share = CsButton(
      key: const Key('snapshot.share'),
      label: l.mediaSaveShare,
      icon: CsIconsBold.shareNetwork,
      onPressed: () => unawaited(widget.onShare()),
    );
    // Side by side; stacked when the text is large.
    final large = MediaQuery.textScalerOf(context).scale(16) > 24;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ClipRRect(
          borderRadius: t.radii.cardBr,
          child: AspectRatio(
            aspectRatio: 16 / 9,
            child: Image.memory(
              widget.jpeg,
              key: const Key('snapshot.picture'),
              fit: BoxFit.cover,
              gaplessPlayback: true,
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        // A computer saves with Save as and shares nothing (ADR 0109).
        if (!PlatformCaps.current.shareSheet)
          save
        else if (large) ...[
          save,
          const SizedBox(height: CsSpace.s12),
          share,
        ] else
          Row(
            children: [
              Expanded(child: save),
              const SizedBox(width: CsSpace.s12),
              Expanded(child: share),
            ],
          ),
      ],
    );
  }
}
