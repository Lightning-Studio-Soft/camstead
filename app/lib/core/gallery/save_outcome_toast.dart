import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// "Saved to Photos" on iOS, "Saved to Gallery" on Android, "Saved" on a
/// computer (a file where the person chose).
String savedLabel(BuildContext context) {
  final caps = PlatformCaps.current;
  if (caps.saveAs) return context.l10n.mediaSaveSavedFile;
  return caps.isIOS
      ? context.l10n.mediaSaveSavedPhotos
      : context.l10n.mediaSaveSavedGallery;
}

/// Says how a download to the gallery went. A refusal offers the app's
/// Settings page, where access is given back.
void showSaveOutcome(BuildContext context, SaveOutcome outcome) {
  if (!context.mounted) return;
  final l = context.l10n;
  switch (outcome) {
    case SaveOutcome.saved:
      CsToast.show(context, savedLabel(context), kind: CsToastKind.success);
    case SaveOutcome.denied:
      CsToast.show(
        context,
        l.mediaSaveDenied,
        kind: CsToastKind.warning,
        actionLabel: l.mediaSaveSettings,
        actionKey: const Key('mediaSave.settings'),
        onAction: () => unawaited(GetIt.I<GallerySaver>().openSettings()),
      );
    case SaveOutcome.noSpace:
      CsToast.show(context, l.mediaSaveNoSpace, kind: CsToastKind.error);
    case SaveOutcome.unsupported:
      CsToast.show(context, l.mediaSaveUnsupported, kind: CsToastKind.error);
    case SaveOutcome.failed:
      CsToast.show(context, l.mediaSaveFailed, kind: CsToastKind.error);
    case SaveOutcome.cancelled:
      break;
  }
}
