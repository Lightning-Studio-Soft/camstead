import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// On the cameras (the owner): [count] RTSPS cameras show a new TLS
/// certificate (ADR 0055), so the hub sends them nothing until it's
/// trusted. A tap asks about the first ([askToTrust]).
class CameraCertificateBanner extends StatelessWidget {
  const CameraCertificateBanner({
    required this.count,
    required this.onTap,
    super.key,
  });

  final int count;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('cameras.certificateChanged'),
      flat: true,
      onTap: onTap,
      semanticsLabel: l.cameraCertificateBanner(count),
      padding: const EdgeInsets.symmetric(
        horizontal: CsSpace.s16,
        vertical: CsSpace.s12,
      ),
      child: Row(
        children: [
          Icon(CsIconsFill.shieldWarning, color: t.colors.warning),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(l.cameraCertificateBanner(count), style: t.text.label),
                Text(l.cameraCertificateBannerHelper, style: t.text.caption),
              ],
            ),
          ),
          Icon(CsIcons.caretRight, color: t.colors.inkMuted),
        ],
      ),
    );
  }
}

/// Asks the owner whether to trust [camera]'s new certificate, and does
/// it with [accept] (a toast says how it went). True once trusted.
Future<bool> askToTrust(
  BuildContext context,
  Camera camera,
  Future<Result<Camera>> Function(Camera camera) accept,
) async {
  final l = context.l10n;
  final ok = await showCsConfirm(
    context,
    title: l.cameraCertificateTrustTitle,
    helper: l.cameraCertificateTrustHelper(camera.name),
    confirmLabel: l.cameraCertificateTrust,
    cancelLabel: l.commonCancel,
    destructive: false,
    confirmKey: const Key('certificate.trust'),
  );
  if (!ok || !context.mounted) return false;
  final result = await accept(camera);
  if (!context.mounted) return result.isOk;
  switch (result) {
    case Ok():
      CsToast.show(
        context,
        l.cameraCertificateTrusted,
        kind: CsToastKind.success,
      );
      return true;
    case Err(:final failure):
      showFailure(context, failure);
      return false;
  }
}
