import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Video through the maker's cloud (Ring, ADR 0061): the question the
/// owner is asked the first time they open such a camera, and the calm
/// state the live view shows while it's off.

/// Asks once whether this camera's video may come through [maker]'s
/// servers: true for "Turn on", false for "Not now", null when the sheet
/// was dismissed without an answer (asked again next time).
Future<bool?> showCloudVideoSheet(
  BuildContext context, {
  required String maker,
}) {
  final name = cloudMakerName(maker);
  return showCsSheet<bool>(
    context,
    title: context.l10n.cloudVideoTitle(name),
    builder: (_) => CloudVideoAsk(maker: maker),
  );
}

/// One more line about what [maker]'s live view is (Blink's, ADR 0066: no
/// plan needed, about 5 minutes a view; SimpliSafe's, ADR 0068: its plan
/// must cover the camera), or null.
String? cloudVideoNote(AppLocalizations l, String maker) => switch (maker) {
  'blink' => l.cloudVideoBlinkNote,
  'tuya' => l.tuyaCloudVideoNote,
  'simplisafe' => l.simplisafePlanNote,
  'wyze' => l.wyzePlanNote,
  'verkada' => l.verkadaCloudVideoNote,
  _ => null,
};

/// What [showCloudVideoSheet] shows under its title: the one line (and
/// the maker's note), then Turn on and Not now, which close it with true
/// or false.
class CloudVideoAsk extends StatelessWidget {
  const CloudVideoAsk({required this.maker, super.key});

  /// `ring` ([cloudMakerName]).
  final String maker;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final name = cloudMakerName(maker);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Padding(
              padding: const EdgeInsets.only(top: CsSpace.s2),
              child: Icon(CsIconsFill.cloud, color: t.colors.primary),
            ),
            const SizedBox(width: CsSpace.s12),
            Expanded(
              child: Text(
                l.cloudVideoLine(name),
                key: const Key('live.cloudVideoLine'),
                style: t.text.body.copyWith(color: t.colors.inkMuted),
              ),
            ),
          ],
        ),
        if (cloudVideoNote(l, maker) case final note?) ...[
          const SizedBox(height: CsSpace.s12),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Padding(
                padding: const EdgeInsets.only(top: CsSpace.s2),
                child: Icon(CsIconsFill.info, color: t.colors.primary),
              ),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Text(
                  note,
                  key: const Key('live.cloudVideoNote'),
                  style: t.text.body.copyWith(color: t.colors.inkMuted),
                ),
              ),
            ],
          ),
        ],
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('live.cloudVideoOn'),
          label: l.cloudVideoTurnOn,
          onPressed: () => Navigator.of(context).pop(true),
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.ghost(
          key: const Key('live.cloudVideoNotNow'),
          label: l.cloudVideoNotNow,
          expand: true,
          size: CsButtonSize.large,
          onPressed: () => Navigator.of(context).pop(false),
        ),
      ],
    );
  }
}

/// Over the live view while this camera's video through [maker]'s cloud
/// is off: one headline, where to turn it on, and the way there for those
/// who can ([onSettings]; null for everyone else).
class CloudVideoOffPanel extends StatelessWidget {
  const CloudVideoOffPanel({required this.maker, this.onSettings, super.key});

  final String maker;
  final VoidCallback? onSettings;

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
              CsPop(
                child: Icon(CsIconsFill.cloudSlash, color: c.ink, size: 32),
              ),
              const SizedBox(height: CsSpace.s8),
              Text(
                l.cloudVideoOff(cloudMakerName(maker)),
                key: const Key('live.cloudVideoOff'),
                style: t.text.headline,
                textAlign: TextAlign.center,
              ),
              Text(
                onSettings == null
                    ? l.cloudVideoOffHelperViewer
                    : l.cloudVideoOffHelper,
                style: t.text.caption,
                textAlign: TextAlign.center,
              ),
              if (onSettings != null) ...[
                const SizedBox(height: CsSpace.s12),
                CsButton(
                  key: const Key('live.cloudVideoSettings'),
                  label: l.cloudVideoSettings,
                  icon: CsIconsFill.gear,
                  expand: false,
                  size: CsButtonSize.compact,
                  onPressed: onSettings,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
