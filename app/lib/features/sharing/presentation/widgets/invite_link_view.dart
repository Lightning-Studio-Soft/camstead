import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/intl.dart';
import 'package:qr_flutter/qr_flutter.dart';

/// A one-time invite: its QR code, when it stops working, and Share.
class InviteLinkView extends StatelessWidget {
  const InviteLinkView({required this.invite, this.onAnother, super.key});

  final PairingCode invite;
  final VoidCallback? onAnother;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          l.sharingInviteScan,
          textAlign: TextAlign.center,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s20),
        Center(
          child: CsEntrance(
            child: Container(
              key: ValueKey(invite.uri),
              padding: const EdgeInsets.all(CsSpace.s16),
              decoration: BoxDecoration(
                // QR codes need dark modules on a light ground.
                color: t.colors.onScrim,
                borderRadius: t.radii.cardBr,
                boxShadow: t.shadowSoft,
              ),
              child: QrImageView(
                key: const Key('invite.qr'),
                data: invite.uri,
                size: 220,
                padding: EdgeInsets.zero,
                eyeStyle: QrEyeStyle(
                  eyeShape: QrEyeShape.square,
                  color: t.colors.scrim,
                ),
                dataModuleStyle: QrDataModuleStyle(
                  dataModuleShape: QrDataModuleShape.square,
                  color: t.colors.scrim,
                ),
                semanticsLabel: l.sharingInviteTitle,
              ),
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        Text(
          l.sharingInviteExpires(
            _when(invite.expiresAt, locale, GetIt.I<AppClock>().now()),
          ),
          key: const Key('invite.expires'),
          textAlign: TextAlign.center,
          style: t.text.caption,
        ),
        const SizedBox(height: CsSpace.s20),
        // A computer copies the link instead (ADR 0109).
        if (PlatformCaps.current.shareSheet)
          CsButton(
            key: const Key('invite.share'),
            label: l.commonShare,
            icon: CsIconsBold.shareNetwork,
            onPressed: () => unawaited(GetIt.I<Sharer>().shareText(invite.uri)),
          )
        else
          CsButton(
            key: const Key('invite.copy'),
            label: l.commonCopyLink,
            icon: CsIconsBold.copy,
            onPressed: () => unawaited(() async {
              await Clipboard.setData(ClipboardData(text: invite.uri));
              if (context.mounted) {
                CsToast.show(
                  context,
                  l.commonLinkCopied,
                  kind: CsToastKind.success,
                );
              }
            }()),
          ),
        if (onAnother != null) ...[
          const SizedBox(height: CsSpace.s8),
          CsButton.ghost(
            key: const Key('invite.another'),
            label: l.sharingInviteAnother,
            onPressed: onAnother,
          ),
        ],
      ],
    );
  }

  /// "5:30 PM" today, else "Oct 12 5:30 PM".
  static String _when(DateTime t, String locale, DateTime now) =>
      sameDay(t.toLocal(), now.toLocal())
      ? clockTime(t, locale)
      : '${DateFormat.MMMd(locale).format(t.toLocal())} ${clockTime(t, locale)}';
}
