import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/settings/presentation/cubit/pair_phone_cubit.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:qr_flutter/qr_flutter.dart';

/// Pair a phone (ADR 0109, the desktop hub): this computer's hub's QR,
/// from Settings → Hub and the tray. Whoever scans it asks to join (ADR
/// 0107), and the owner lets them in from Requests, which shows here as
/// they come.
class PairPhoneScreen extends StatelessWidget {
  const PairPhoneScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) => GetIt.I<PairPhoneCubit>(param1: hub)..load().ignore(),
      child: const PairPhoneView(),
    ),
  );
}

/// The page under a [PairPhoneCubit] from the context.
class PairPhoneView extends StatelessWidget {
  const PairPhoneView({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final cubit = context.read<PairPhoneCubit>();
    return Scaffold(
      appBar: CsAppBar(title: Text(l.desktopHubPairPhone)),
      body: BlocBuilder<PairPhoneCubit, PairPhoneState>(
        builder: (context, s) => ListView(
          key: const Key('pairPhone.list'),
          padding: CsLayout.inset(
            context,
            const EdgeInsets.fromLTRB(
              CsSpace.screen,
              CsSpace.s8,
              CsSpace.screen,
              CsSpace.s40,
            ),
            max: CsLayout.maxFocused,
          ),
          children: [
            Text(
              l.desktopHubPairScan,
              textAlign: TextAlign.center,
              style: t.text.body.copyWith(color: t.colors.inkMuted),
            ),
            const SizedBox(height: CsSpace.s20),
            Center(
              child: switch (s) {
                PairPhoneState(:final link?) => CsEntrance(
                  child: Container(
                    key: ValueKey(link),
                    padding: const EdgeInsets.all(CsSpace.s16),
                    decoration: BoxDecoration(
                      // QR codes need dark modules on a light ground.
                      color: t.colors.onScrim,
                      borderRadius: t.radii.cardBr,
                      boxShadow: t.shadowSoft,
                    ),
                    child: QrImageView(
                      key: const Key('pairPhone.qr'),
                      data: link,
                      size: 240,
                      padding: EdgeInsets.zero,
                      eyeStyle: QrEyeStyle(
                        eyeShape: QrEyeShape.square,
                        color: t.colors.scrim,
                      ),
                      dataModuleStyle: QrDataModuleStyle(
                        dataModuleShape: QrDataModuleShape.square,
                        color: t.colors.scrim,
                      ),
                      semanticsLabel: l.desktopHubPairPhone,
                    ),
                  ),
                ),
                PairPhoneState(failed: true) => CsEmptyState(
                  key: const Key('pairPhone.failed'),
                  icon: CsIcons.qrCode,
                  title: l.desktopHubFailed,
                ),
                _ => CsSkeleton(
                  height: 272,
                  width: 272,
                  radius: t.radii.cardBr,
                ),
              },
            ),
            const SizedBox(height: CsSpace.s12),
            if (s.expiresAt case final until?)
              Text(
                l.desktopHubPairUntil(clockTime(until, locale)),
                key: const Key('pairPhone.expires'),
                textAlign: TextAlign.center,
                style: t.text.caption,
              ),
            const SizedBox(height: CsSpace.s4),
            Text(
              l.desktopHubPairAsk,
              textAlign: TextAlign.center,
              style: t.text.caption.copyWith(color: t.colors.inkMuted),
            ),
            if (s.requests.isNotEmpty) ...[
              const SizedBox(height: CsSpace.s16),
              CsGroup(
                children: [
                  CsRow(
                    key: const Key('pairPhone.requests'),
                    icon: CsIconsFill.userPlus,
                    title: l.pairRequestsTitle,
                    value: l.pairRequestsCount(s.requests.length),
                    onTap: () => unawaited(context.push(SharingPaths.requests)),
                  ),
                ],
              ),
            ],
            const SizedBox(height: CsSpace.s20),
            Row(
              children: [
                Expanded(
                  child: CsButton.secondary(
                    key: const Key('pairPhone.copy'),
                    label: l.commonCopyLink,
                    icon: CsIconsBold.copy,
                    onPressed: s.link == null
                        ? null
                        : () => unawaited(() async {
                            await Clipboard.setData(
                              ClipboardData(text: s.link!),
                            );
                            if (context.mounted) {
                              CsToast.show(
                                context,
                                l.commonLinkCopied,
                                kind: CsToastKind.success,
                              );
                            }
                          }()),
                  ),
                ),
                const SizedBox(width: CsSpace.s12),
                Expanded(
                  child: CsButton.secondary(
                    key: const Key('pairPhone.new'),
                    label: l.desktopHubPairNew,
                    icon: CsIconsBold.arrowsClockwise,
                    onPressed: s.loading ? null : () => unawaited(cubit.load()),
                  ),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
