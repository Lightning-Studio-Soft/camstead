import 'dart:async';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_labels.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/camera_wifi/camera_wifi_routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Network: its address (from the router or fixed), DNS,
/// services and ports, and outside access. Services the hub needs stay on;
/// UPnP only switches off; Reolink's cloud connection (P2P) is the owner's
/// switch, off recommended (ADR 0043). A new address moves the camera, and
/// the hub follows it (ADR 0041).
class NetworkScreen extends StatelessWidget {
  const NetworkScreen({required this.cameraId, this.capabilities, super.key});
  final String cameraId;

  /// What Camera settings knew of the camera: with `wifi`, the page opens
  /// with a Wi-Fi row (ADR 0045).
  final AdminCapabilities? capabilities;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => adminGate(
      context,
      hub,
      title: context.l10n.adminNetworkTitle,
      child: BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = NetworkCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: NetworkView(
          onWifi: capabilities?.wifi ?? false
              ? () => unawaited(context.push(CameraWifiPaths.wifi(cameraId)))
              : null,
        ),
      ),
    ),
  );
}

class NetworkView extends StatelessWidget {
  const NetworkView({this.onWifi, super.key});

  /// Opens the camera's Wi-Fi; null leaves its row out.
  final VoidCallback? onWifi;

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<NetworkCubit, AdminState<NetworkSettings>>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) =>
            showAdminEffect(context, s, saved: context.l10n.adminNetworkSaved),
        builder: (context, s) {
          final cubit = context.read<NetworkCubit>();
          return AdminPage<NetworkSettings>(
            title: context.l10n.adminNetworkTitle,
            keyPrefix: 'network',
            state: s,
            canEdit: cubit.canEdit,
            onReload: () => unawaited(cubit.load()),
            unsupportedIcon: CsIcons.network,
            body: (n) => _body(context, n, editable: cubit.canEdit && !s.busy),
          );
        },
      );

  List<Widget> _body(
    BuildContext context,
    NetworkSettings n, {
    required bool editable,
  }) {
    final l = context.l10n;
    final cubit = context.read<NetworkCubit>();
    final move = n.moving;
    return [
      // The camera's Wi-Fi (ADR 0045).
      if (onWifi case final open?) ...[
        CsGroup(
          children: [
            CsRow(
              key: const Key('network.wifi'),
              icon: n.link == 'lan' ? CsIcons.wifiSlash : CsIcons.wifiHigh,
              title: l.cameraWifiTitle,
              subtitle: l.cameraWifiHint,
              value: n.link == 'lan' ? l.cameraWifiLinkCable : null,
              onTap: open,
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s16),
      ],
      if (move != null) ...[
        _MoveCard(
          move: move,
          onFind: editable && move.state == MoveState.lost
              ? () => unawaited(cubit.locate())
              : null,
        ),
        const SizedBox(height: CsSpace.s16),
      ],
      CsGroup(
        key: const Key('network.address'),
        children: [
          CsRow(
            key: const Key('network.mode'),
            icon: CsIcons.treeStructure,
            title: l.adminAddressType,
            value: n.mode == AddressMode.dhcp ? l.adminDhcp : l.adminStatic,
            showChevron: editable,
            onTap: editable ? () => unawaited(_address(context, n)) : null,
          ),
          CsRow(
            icon: CsIcons.mapPin,
            title: l.adminIpAddress,
            value: n.address,
            showChevron: false,
          ),
          CsRow(
            icon: CsIcons.network,
            title: l.adminMask,
            value: n.mask,
            showChevron: false,
          ),
          CsRow(
            icon: CsIcons.plugsConnected,
            title: l.adminGateway,
            value: n.gateway,
            showChevron: false,
          ),
        ],
      ),
      const SizedBox(height: CsSpace.s16),
      CsGroup(
        key: const Key('network.dns'),
        children: [
          if (n.mode == AddressMode.dhcp)
            CsSwitchRow(
              key: const Key('network.dnsAuto'),
              icon: CsIcons.globe,
              title: l.adminDnsAuto,
              value: n.dnsAuto,
              onChanged: editable
                  ? (on) => unawaited(cubit.setDnsAuto(on: on))
                  : null,
            ),
          for (final (primary, value) in [
            (true, n.dnsPrimary),
            (false, n.dnsSecondary),
          ])
            CsRow(
              key: Key('network.dns.${primary ? 'primary' : 'secondary'}'),
              icon: CsIcons.globeHemisphereWest,
              title: primary ? l.adminDnsPrimary : l.adminDnsSecondary,
              value: isBlankValue(value) ? l.commonNotSet : value,
              showChevron: editable && !n.dnsAuto,
              onTap: editable && !n.dnsAuto
                  ? () => unawaited(
                      _dns(context, primary: primary, current: value),
                    )
                  : null,
            ),
        ],
      ),
      CsSectionHeader(title: l.adminServices),
      CsGroup(
        key: const Key('network.services'),
        children: [
          for (final s in n.services)
            CsRow(
              key: Key('network.service.${s.kind.name}'),
              title: serviceLabel(s.kind),
              value: l.adminPort(s.port),
              subtitle: s.needed
                  ? l.adminNeeded
                  : (s.alwaysOn ? l.adminAlwaysOn : null),
              showChevron: false,
              onTap: editable && s.editable
                  ? () => unawaited(_port(context, s))
                  : null,
              trailing: Switch(
                key: Key('network.service.${s.kind.name}.switch'),
                value: s.enabled,
                onChanged: editable && s.editable
                    ? (on) => unawaited(cubit.setService(s.kind, enabled: on))
                    : null,
              ),
            ),
        ],
      ),
      if (n.upnp != null || n.p2p != null) ...[
        CsSectionHeader(title: l.adminRemoteAccess),
        CsGroup(
          key: const Key('network.remote'),
          children: [
            if (n.upnp case final upnp?)
              CsRow(
                key: const Key('network.upnp'),
                icon: CsIcons.broadcast,
                title: l.adminUpnp,
                subtitle: l.adminUpnpHint,
                value: upnp ? null : l.adminOff,
                showChevron: false,
                // On: it may go off. Off: it stays off.
                trailing: upnp
                    ? Switch(
                        key: const Key('network.upnp.switch'),
                        value: true,
                        onChanged: editable
                            ? (_) => unawaited(cubit.upnpOff())
                            : null,
                      )
                    : null,
              ),
            // Reolink's cloud connection (ADR 0043): the owner's switch,
            // off recommended; turning it on asks first.
            if (n.p2p case final p2p?)
              CsSwitchRow(
                key: const Key('network.p2p'),
                icon: p2p ? CsIcons.cloud : CsIcons.cloudSlash,
                title: l.timeP2pCloud,
                // On: what Camstead does with it, here beside the switch.
                subtitle: p2p ? l.timeP2pCloudFootnote : l.timeP2pCloudHint,
                value: p2p,
                onChanged: editable
                    ? (on) => unawaited(_p2p(context, on: on))
                    : null,
              ),
          ],
        ),
      ],
      if (n.mac case final mac?) CsFootnote(l.adminMac(mac)),
    ];
  }

  Future<void> _address(BuildContext context, NetworkSettings n) async {
    final l = context.l10n;
    final cubit = context.read<NetworkCubit>();
    final picked = await showCsSheet<NetworkAddress>(
      context,
      title: l.adminAddressTitle,
      builder: (_) => NetworkAddressForm(initial: n),
    );
    if (picked == null || !context.mounted) return;
    final same =
        picked.mode == n.mode &&
        (picked.mode == AddressMode.dhcp ||
            (picked.address == n.address &&
                picked.mask == n.mask &&
                picked.gateway == n.gateway));
    if (same) return;
    final ok = await showCsConfirm(
      context,
      title: l.adminMoveConfirm,
      helper: l.adminMoveHelper,
      confirmLabel: l.adminMoveAction,
      cancelLabel: l.commonCancel,
      destructive: false,
      confirmKey: const Key('network.move.confirm'),
    );
    if (!ok) return;
    if (picked.mode == AddressMode.dhcp) {
      await cubit.useDhcp();
    } else {
      await cubit.setStatic(
        address: picked.address,
        mask: picked.mask,
        gateway: picked.gateway,
      );
    }
  }

  /// Off at once; on only once confirmed (Reolink's servers reach it then).
  Future<void> _p2p(BuildContext context, {required bool on}) async {
    final l = context.l10n;
    final cubit = context.read<NetworkCubit>();
    if (on) {
      final ok = await showCsConfirm(
        context,
        title: l.timeP2pCloudOnTitle,
        helper: l.timeP2pCloudOnHelper,
        confirmLabel: l.timeP2pCloudOnAction,
        cancelLabel: l.commonCancel,
        destructive: false,
        confirmKey: const Key('network.p2p.confirm'),
      );
      if (!ok) return;
    }
    await cubit.setP2p(on: on);
  }

  Future<void> _dns(
    BuildContext context, {
    required bool primary,
    required String current,
  }) async {
    final l = context.l10n;
    final cubit = context.read<NetworkCubit>();
    final v = await showAdminFieldSheet(
      context,
      title: primary ? l.adminDnsPrimary : l.adminDnsSecondary,
      label: primary ? l.adminDnsPrimary : l.adminDnsSecondary,
      initial: current,
      problem: l.adminDnsProblem,
      valid: (v) => Ipv4.parse(v) != null || (!primary && v.isEmpty),
      fieldKey: const Key('network.dns.field'),
    );
    if (v == null || v == current) return;
    await (primary ? cubit.setDns(primary: v) : cubit.setDns(secondary: v));
  }

  Future<void> _port(BuildContext context, NetworkService s) async {
    final l = context.l10n;
    final cubit = context.read<NetworkCubit>();
    final v = await showAdminFieldSheet(
      context,
      title: l.adminPortTitle(serviceLabel(s.kind)),
      label: l.adminPortTitle(serviceLabel(s.kind)),
      initial: '${s.port}',
      problem: l.adminPortProblem,
      port: true,
      valid: (v) => cubit.portFree(s.kind, int.tryParse(v) ?? 0),
      fieldKey: const Key('network.port.field'),
    );
    final port = int.tryParse(v ?? '');
    if (port == null || port == s.port) return;
    await cubit.setService(s.kind, port: port);
  }
}

/// Where the camera is going, and Find it when the hub lost it.
class _MoveCard extends StatelessWidget {
  const _MoveCard({required this.move, this.onFind});
  final NetworkMove move;
  final VoidCallback? onFind;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final lost = move.state == MoveState.lost;
    return CsCard(
      key: const Key('network.moving'),
      child: Row(
        children: [
          Icon(switch (move.state) {
            MoveState.following => CsIcons.arrowsClockwise,
            MoveState.moved => CsIconsFill.checkCircle,
            MoveState.lost => CsIconsFill.warningCircle,
          }, color: lost ? t.colors.warning : t.colors.primary),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Text(switch (move.state) {
              MoveState.following => l.adminFollowing,
              MoveState.moved => l.adminMoved(move.to ?? move.from),
              MoveState.lost => l.adminLost,
            }, style: t.text.label),
          ),
          if (lost)
            CsButton(
              key: const Key('network.find'),
              label: l.adminFindIt,
              size: CsButtonSize.compact,
              expand: false,
              onPressed: onFind,
            ),
        ],
      ),
    );
  }
}

class NetworkAddress {
  const NetworkAddress(this.mode, this.address, this.mask, this.gateway);
  final AddressMode mode;
  final String address;
  final String mask;
  final String gateway;
}

/// From the router, or fixed: its address, mask and gateway, checked.
class NetworkAddressForm extends StatefulWidget {
  const NetworkAddressForm({required this.initial, super.key});
  final NetworkSettings initial;

  @override
  State<NetworkAddressForm> createState() => _NetworkAddressFormState();
}

class _NetworkAddressFormState extends State<NetworkAddressForm> {
  late AddressMode _mode = widget.initial.mode;
  late final _address = TextEditingController(text: widget.initial.address);
  late final _mask = TextEditingController(text: widget.initial.mask);
  late final _gateway = TextEditingController(text: widget.initial.gateway);
  var _tried = false;

  @override
  void dispose() {
    for (final c in [_address, _mask, _gateway]) {
      c.dispose();
    }
    super.dispose();
  }

  String? get _problem => _mode == AddressMode.dhcp
      ? null
      : Ipv4.hostProblem(_address.text, _mask.text, _gateway.text);

  void _submit() {
    if (_problem != null) {
      setState(() => _tried = true);
      return;
    }
    Navigator.of(context).pop(
      NetworkAddress(
        _mode,
        _address.text.trim(),
        _mask.text.trim(),
        _gateway.text.trim(),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final problem = _tried ? _problem : null;
    Widget field(String label, TextEditingController c, String key) => Padding(
      padding: const EdgeInsets.only(top: CsSpace.s8),
      child: TextField(
        key: Key(key),
        controller: c,
        autocorrect: false,
        keyboardType: const TextInputType.numberWithOptions(decimal: true),
        inputFormatters: [FilteringTextInputFormatter.allow(RegExp('[0-9.]'))],
        decoration: InputDecoration(labelText: label),
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        CsSegmented<AddressMode>(
          key: const Key('network.form.mode'),
          segments: [
            CsSegment(
              value: AddressMode.dhcp,
              label: l.adminDhcp,
              key: const Key('network.form.dhcp'),
            ),
            CsSegment(
              value: AddressMode.static,
              label: l.adminStatic,
              key: const Key('network.form.static'),
            ),
          ],
          selected: _mode,
          onChanged: (m) => setState(() => _mode = m),
        ),
        if (_mode == AddressMode.static) ...[
          field(l.adminIpAddress, _address, 'network.form.address'),
          field(l.adminMask, _mask, 'network.form.mask'),
          field(l.adminGateway, _gateway, 'network.form.gateway'),
        ],
        if (problem != null)
          Padding(
            padding: const EdgeInsets.only(top: CsSpace.s8),
            child: Text(
              l.adminAddressProblem,
              key: const Key('network.form.problem'),
              style: context.cs.text.caption.copyWith(
                color: context.cs.colors.danger,
              ),
            ),
          ),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('network.form.save'),
          label: l.commonSave,
          onPressed: _submit,
        ),
      ],
    );
  }
}
