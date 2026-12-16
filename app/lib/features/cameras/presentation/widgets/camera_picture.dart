import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// What a camera the hub can't sign in to says: its password changed, or
/// the hub lost it and waits for it (ADR 0044). A Ring camera whose
/// sign-in Ring revoked: sign in to Ring again (ADR 0061).
String authFailedLabel(AppLocalizations l, Camera camera) {
  if (camera.signInMaker case final maker?) {
    return l.cloudVideoSignInAgain(cloudMakerName(maker));
  }
  return camera.needsPassword
      ? l.cameraPasswordsNeeded(1)
      : l.camerasAuthFailed;
}

/// A camera's latest picture. New pictures cross-fade over the old one;
/// before the first, a shimmer; offline / wrong password / privacy mode show
/// a calm state instead (never the last picture from before privacy mode).
class CameraPicture extends StatelessWidget {
  const CameraPicture({
    required this.camera,
    required this.bytes,
    this.version,
    this.compact = false,
    this.away = false,
    super.key,
  });

  final Camera camera;
  final Uint8List? bytes;

  /// Changes when a new picture arrives (its time), to cross-fade.
  final Object? version;

  /// Small thumbnails: icon only.
  final bool compact;

  /// Phone only, away from the home's Wi-Fi (ADR 0048): a camera that
  /// doesn't answer is out of reach, even while it's being tried again.
  final bool away;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final status = camera.status;
    final unreachable =
        away &&
        (status == CameraStatus.offline || status == CameraStatus.connecting);
    if (unreachable ||
        camera.certificateChanged != null ||
        (status != CameraStatus.online && status != CameraStatus.connecting)) {
      final (icon, label) = switch (status) {
        _ when unreachable => (CsIcons.wifiSlash, l.networkOutOfReach),
        // A new certificate stops its video (ADR 0055).
        _ when camera.certificateChanged != null => (
          CsIcons.shieldWarning,
          l.cameraCertificateChanged,
        ),
        CameraStatus.authFailed => (
          CsIcons.lockKey,
          authFailedLabel(l, camera),
        ),
        CameraStatus.privacy => (CsIcons.eyeSlash, l.camerasPrivacy),
        _ => (CsIcons.cameraSlash, l.camerasOffline),
      };
      return ColoredBox(
        color: t.colors.surface,
        child: Center(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, size: compact ? 20 : 28, color: t.colors.inkMuted),
              if (!compact) ...[
                const SizedBox(height: CsSpace.s6),
                Text(label, style: t.text.caption),
              ],
            ],
          ),
        ),
      );
    }
    if (!camera.capabilities.snapshot) {
      // A camera with no picture (H.265 with none of its own: the hub
      // makes them only from H.264 keyframes, ADR 0106): a calm
      // placeholder, not a shimmer that never ends.
      return ColoredBox(
        color: t.colors.surface,
        child: Center(
          child: Icon(
            CsIcons.videoCamera,
            size: compact ? 22 : 30,
            color: t.colors.inkMuted,
          ),
        ),
      );
    }
    final b = bytes;
    return AnimatedSwitcher(
      duration: CsMotion.of(context, CsMotion.slow),
      layoutBuilder: (current, previous) =>
          Stack(fit: StackFit.expand, children: [...previous, ?current]),
      child: b == null
          ? CsShimmer(
              key: const ValueKey('loading'),
              child: ColoredBox(color: t.colors.surface),
            )
          : Image.memory(
              b,
              key: ValueKey(version ?? b.length),
              fit: BoxFit.cover,
              gaplessPlayback: true,
              excludeFromSemantics: true,
              cacheWidth: 720,
            ),
    );
  }
}
