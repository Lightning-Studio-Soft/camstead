import 'dart:async';

import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/camera_wifi/presentation/cubit/camera_wifi_cubit.dart';
import 'package:camstead/features/camera_wifi/presentation/widgets/camera_wifi_widgets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Camera settings → Network → Wi-Fi (ADR 0045): the network the camera
/// is on, its signal, band and link, and Change network: the networks it
/// sees (or a typed name), a password, a confirmation that it goes offline
/// for a moment, then how the switch went. Works the same with a hub and in
/// Phone only (the hub inside the app). Owners switch; admins read.
class CameraWifiScreen extends StatelessWidget {
  const CameraWifiScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => adminGate(
      context,
      hub,
      title: context.l10n.cameraWifiTitle,
      child: BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = CameraWifiCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const CameraWifiView(),
      ),
    ),
  );
}

class CameraWifiView extends StatelessWidget {
  const CameraWifiView({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final cubit = context.read<CameraWifiCubit>();
    return BlocConsumer<CameraWifiCubit, CameraWifiState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case CameraWifiEffect.changed:
            CsToast.show(
              context,
              l.adminTimeChanged,
              kind: CsToastKind.warning,
            );
          case CameraWifiEffect.failed:
            if (s.failure?.kind == FailureKind.offline) {
              showFailure(context, s.failure);
            } else {
              CsToast.show(
                context,
                wifiFailureText(l, s.failure),
                kind: CsToastKind.error,
              );
            }
          case null:
            break;
        }
      },
      builder: (context, s) {
        final w = s.wifi;
        final parts = <Widget>[
          if (!cubit.canEdit) CsNotice(l.adminOwnerOnly),
          ...?(w == null ? null : _body(context, s, w)),
        ];
        return Scaffold(
          appBar: CsAppBar(
            title: Text(l.cameraWifiTitle),
            actions: [
              IconButton(
                key: const Key('cameraWifi.reload'),
                tooltip: l.commonRetry,
                icon: const Icon(CsIcons.arrowClockwise),
                onPressed: s.loading || s.trying != null
                    ? null
                    : () => unawaited(cubit.load()),
              ),
            ],
          ),
          body: ListView(
            key: const Key('cameraWifi.list'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                CsSpace.s40,
              ),
            ),
            children: [
              if (w == null && s.loading)
                CsSkeleton(height: 240, radius: t.radii.cardBr)
              else if (s.unsupported)
                CsEmptyState(
                  key: const Key('cameraWifi.unsupported'),
                  icon: CsIcons.wifiSlash,
                  title: l.adminUnsupported,
                )
              else if (w == null)
                CsEmptyState(
                  icon: CsIcons.wifiSlash,
                  title: wifiFailureText(l, s.failure),
                  actionLabel: l.commonRetry,
                  onAction: () => unawaited(cubit.load()),
                )
              else
                for (final (i, p) in parts.indexed)
                  CsEntrance(index: i, child: p),
            ],
          ),
        );
      },
    );
  }

  List<Widget> _body(BuildContext context, CameraWifiState s, CameraWifi w) {
    final l = context.l10n;
    final cubit = context.read<CameraWifiCubit>();
    final signal = w.signal;
    final going = w.change?.state.going ?? false;
    return [
      if (s.trying != null || w.change != null) ...[
        WifiStatusCard(
          wifi: w,
          trying: s.trying,
          finding: s.locating,
          onFind: () => unawaited(cubit.locate()),
        ),
        const SizedBox(height: CsSpace.s16),
      ],
      CsGroup(
        key: const Key('cameraWifi.current'),
        children: [
          CsRow(
            key: const Key('cameraWifi.ssid'),
            icon: w.wired ? CsIcons.plugsConnected : wifiIcon(signal?.bars),
            title: l.cameraWifiNetwork,
            value: w.ssid.isEmpty ? l.commonNotSet : w.ssid,
            showChevron: false,
          ),
          if (signal != null && !going)
            CsRow(
              key: const Key('cameraWifi.signal'),
              icon: CsIcons.cellSignalHigh,
              title: l.cameraWifiSignal,
              subtitle: joinDot([
                barsLabel(l, signal.bars),
                if (signal.dbm case final d?) l.cameraWifiDbm(d),
              ]),
              trailing: SignalBars(bars: signal.bars),
              showChevron: false,
            ),
          if (w.band case final b? when !w.wired)
            CsRow(
              key: const Key('cameraWifi.band'),
              icon: CsIcons.broadcast,
              title: l.cameraWifiBand,
              value: bandLabel(l, b),
              showChevron: false,
            ),
          if (w.link case final link?)
            CsRow(
              key: const Key('cameraWifi.link'),
              icon: CsIcons.network,
              title: l.cameraWifiLink,
              value: linkLabel(l, link),
              showChevron: false,
            ),
        ],
      ),
      if (w.wired) CsFootnote(l.cameraWifiCableNote),
      if (cubit.canEdit) ...[
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('cameraWifi.change'),
          label: l.cameraWifiChange,
          icon: CsIcons.wifiHigh,
          loading: s.trying != null,
          onPressed: s.busy ? null : () => unawaited(_change(context, w)),
        ),
      ],
    ];
  }

  /// Change network: pick (or type) one, its password, the confirmation,
  /// then the switch.
  Future<void> _change(BuildContext context, CameraWifi w) async {
    final l = context.l10n;
    final cubit = context.read<CameraWifiCubit>();
    if (w.canScan) unawaited(cubit.scan());
    final pick = await showCsSheet<WifiPick>(
      context,
      title: l.cameraWifiPickTitle,
      scrollable: true,
      builder: (_) => BlocProvider.value(
        value: cubit,
        child: BlocBuilder<CameraWifiCubit, CameraWifiState>(
          builder: (context, s) => WifiNetworkList(
            current: w.ssid,
            networks: w.canScan ? s.networks : const [],
            scanning: s.scanning,
            failure: s.scanFailure,
            onRetry: () => unawaited(cubit.scan()),
            onPick: (p) => Navigator.of(context).pop(p),
          ),
        ),
      ),
    );
    if (pick == null || !context.mounted) return;
    final network = pick.network;
    String ssid;
    var password = '';
    if (network != null && !network.secured) {
      ssid = network.ssid;
    } else {
      final typed = await showCsSheet<(String, String)>(
        context,
        title: l.cameraWifiJoinTitle,
        scrollable: true,
        builder: (_) => WifiJoinForm(network: network),
      );
      if (typed == null || !context.mounted) return;
      (ssid, password) = typed;
    }
    final ok = await showCsConfirm(
      context,
      title: l.cameraWifiConfirmTitle,
      helper: l.cameraWifiConfirmHelper,
      confirmLabel: l.cameraWifiConfirmAction,
      cancelLabel: l.commonCancel,
      destructive: false,
      confirmKey: const Key('cameraWifi.confirm'),
    );
    if (!ok) return;
    await cubit.change(ssid, password);
  }
}
