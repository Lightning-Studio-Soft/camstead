import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/gallery/save_outcome_toast.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Download (to Photos or the gallery) and Share for a video that's ready,
/// side by side at the end of the line; they wrap at large text.
class SaveShareBar extends StatefulWidget {
  const SaveShareBar({
    required this.onSave,
    required this.onShare,
    required this.keyPrefix,
    super.key,
  });

  /// Saves and says how it went (null: nothing to save).
  final Future<SaveOutcome?> Function() onSave;
  final Future<void> Function() onShare;

  /// `cloudClips` gives `cloudClips.download` and `cloudClips.share`.
  final String keyPrefix;

  @override
  State<SaveShareBar> createState() => _SaveShareBarState();
}

class _SaveShareBarState extends State<SaveShareBar> {
  var _saving = false;

  Future<void> _save() async {
    setState(() => _saving = true);
    final outcome = await widget.onSave();
    if (!mounted) return;
    setState(() => _saving = false);
    if (outcome != null) showSaveOutcome(context, outcome);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Wrap(
      alignment: WrapAlignment.end,
      spacing: CsSpace.s8,
      runSpacing: CsSpace.s4,
      children: [
        CsButton.ghost(
          key: Key('${widget.keyPrefix}.download'),
          label: l.mediaSaveDownload,
          icon: CsIconsBold.downloadSimple,
          loading: _saving,
          onPressed: _saving ? null : () => unawaited(_save()),
        ),
        // A computer saves with Save as (ADR 0109).
        if (PlatformCaps.current.shareSheet)
          CsButton.ghost(
            key: Key('${widget.keyPrefix}.share'),
            label: l.mediaSaveShare,
            icon: CsIconsBold.shareNetwork,
            onPressed: () => unawaited(widget.onShare()),
          ),
      ],
    );
  }
}
