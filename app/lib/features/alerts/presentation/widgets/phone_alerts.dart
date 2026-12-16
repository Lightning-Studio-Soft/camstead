import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// Reads whether this phone allows alerts, again each time the app comes
/// back: null while unknown.
class PhoneAlerts extends StatefulWidget {
  const PhoneAlerts({required this.builder, super.key});

  final Widget Function(
    BuildContext context,
    AlertAccess? access,
    VoidCallback open,
  )
  builder;

  @override
  State<PhoneAlerts> createState() => _PhoneAlertsState();
}

class _PhoneAlertsState extends State<PhoneAlerts> {
  AlertAccess? _access;
  late final AppLifecycleListener _life;

  @override
  void initState() {
    super.initState();
    _life = AppLifecycleListener(onResume: () => unawaited(_read()));
    unawaited(_read());
  }

  @override
  void dispose() {
    _life.dispose();
    super.dispose();
  }

  Future<void> _read() async {
    final access = await alertPermission().status();
    if (mounted) setState(() => _access = access);
  }

  /// The alerts sheet: it says why, then asks, then sends a test.
  Future<void> _open() async {
    final hub = GetIt.I<HubSessions>().active;
    if (hub == null) return;
    await showAlertsSheet(context, hub: hub);
    await _read();
  }

  @override
  Widget build(BuildContext context) =>
      widget.builder(context, _access, () => unawaited(_open()));
}

/// "Alerts on this phone", On or Off.
class PhoneAlertsRow extends StatelessWidget {
  const PhoneAlertsRow({required this.on, required this.onTap, super.key});
  final bool on;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsRow(
      key: const Key('alerts.phone'),
      icon: on ? CsIconsFill.bellRinging : CsIcons.bellSlash,
      title: PlatformCaps.current.desktop
          ? l.onboardingAlertsHereComputer
          : l.onboardingAlertsHere,
      value: on ? l.camerasWhatsOnOn : l.camerasWhatsOnOff,
      onTap: onTap,
    );
  }
}
