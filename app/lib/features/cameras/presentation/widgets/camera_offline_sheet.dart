import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// An offline camera's tile, tapped (finding 11): why it shows nothing,
/// what to look at, and "Check it", which has the hub look for it again.
/// Returns the camera when it answers again (the caller opens it), else
/// null.
Future<Camera?> showCameraOfflineSheet(
  BuildContext context, {
  required HubRepository hub,
  required Camera camera,
}) => showCsSheet<Camera>(
  context,
  title: context.l10n.camerasOfflineTitle,
  builder: (_) => CameraOfflineSheet(hub: hub, camera: camera),
);

class CameraOfflineSheet extends StatefulWidget {
  const CameraOfflineSheet({
    required this.hub,
    required this.camera,
    super.key,
  });
  final HubRepository hub;
  final Camera camera;

  @override
  State<CameraOfflineSheet> createState() => _CameraOfflineSheetState();
}

class _CameraOfflineSheetState extends State<CameraOfflineSheet> {
  var _checking = false;
  var _still = false;

  /// The hub looks for it on the network (it may have a new address), then
  /// reads it again.
  Future<void> _check() async {
    setState(() {
      _checking = true;
      _still = false;
    });
    final hub = widget.hub;
    final id = widget.camera.id;
    if (hub.role.manages && widget.camera.capabilities.admin.network) {
      await hub.locateCamera(id);
    }
    final r = await hub.camera(id);
    if (!mounted) return;
    final camera = r.valueOrNull;
    if (camera != null && camera.isOnline) {
      Navigator.of(context).pop(camera);
      return;
    }
    setState(() {
      _checking = false;
      _still = true;
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final reason = !phoneOnlyActive()
        ? l.camerasOfflineReason
        : onThisComputer()
        ? l.camerasOfflineReasonComputer
        : l.camerasOfflineReasonPhone;
    return Column(
      key: const Key('offline.sheet'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          reason,
          key: const Key('offline.reason'),
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            CsRow(icon: CsIcons.plug, title: l.camerasOfflinePower),
            CsRow(icon: CsIcons.wifiHigh, title: l.camerasOfflineWifi),
          ],
        ),
        const SizedBox(height: CsSpace.s20),
        AnimatedSwitcher(
          duration: CsMotion.of(context, CsMotion.fast),
          child: _still
              ? Padding(
                  key: const Key('offline.still'),
                  padding: const EdgeInsets.only(bottom: CsSpace.s12),
                  child: Text(
                    l.camerasOfflineStill,
                    style: t.text.label.copyWith(color: t.colors.warning),
                    textAlign: TextAlign.center,
                  ),
                )
              : const SizedBox.shrink(),
        ),
        CsButton(
          key: const Key('offline.check'),
          label: l.camerasOfflineCheck,
          icon: CsIconsBold.arrowClockwise,
          loading: _checking,
          onPressed: _checking ? null : () => unawaited(_check()),
        ),
      ],
    );
  }
}
