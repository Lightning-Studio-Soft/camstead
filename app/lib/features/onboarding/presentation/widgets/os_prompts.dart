import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// The system prompt this computer shows when it becomes the hub.
enum OsPrompt {
  /// Windows Firewall: the app asks Windows (UAC) to run itself as an
  /// administrator once and adds the hub's rules, Private networks only.
  firewall,

  /// macOS: "Find devices on local networks" (cameras, phones at home).
  localNetwork,
}

/// The prompt the system will show next on this computer, if it hasn't yet.
OsPrompt? osPromptAhead({PlatformCaps? caps, LocalPrefs? prefs}) {
  final c = caps ?? PlatformCaps.current;
  final p =
      prefs ??
      (GetIt.I.isRegistered<LocalPrefs>() ? GetIt.I<LocalPrefs>() : null);
  if (c.isWindows) {
    return (p?.getBool(LocalPrefs.kHubFirewall) ?? false)
        ? null
        : OsPrompt.firewall;
  }
  if (c.isMacOS) {
    return (p?.getBool(kLocalNetworkExplained) ?? false)
        ? null
        : OsPrompt.localNetwork;
  }
  return null;
}

/// macOS: the Local Network prompt was explained once (macOS asks once).
const kLocalNetworkExplained = 'hub.desktop.localNetworkExplained';

/// Says why before the system asks (2026-12-04): Windows' firewall or
/// macOS' local network, then Continue (true) or Not now (false). Nothing
/// to say elsewhere, or once it was said: true at once.
Future<bool> explainOsPrompt(BuildContext context, {PlatformCaps? caps}) async {
  final prompt = osPromptAhead(caps: caps);
  if (prompt == null) return true;
  final ok = await showCsSheet<bool>(
    context,
    scrollable: true,
    builder: (_) => OsPromptSheet(prompt: prompt),
  );
  if ((ok ?? false) && prompt == OsPrompt.localNetwork) {
    if (GetIt.I.isRegistered<LocalPrefs>()) {
      await GetIt.I<LocalPrefs>().setBool(kLocalNetworkExplained, value: true);
    }
  }
  return ok ?? false;
}

class OsPromptSheet extends StatelessWidget {
  const OsPromptSheet({required this.prompt, super.key});
  final OsPrompt prompt;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final (icon, title, helper, reason) = switch (prompt) {
      OsPrompt.firewall => (
        CsIconsFill.shieldCheck,
        l.onboardingFirewallTitle,
        l.onboardingFirewallHelper,
        l.onboardingFirewallReason,
      ),
      OsPrompt.localNetwork => (
        CsIconsFill.wifiHigh,
        l.onboardingLocalNetworkTitle,
        l.onboardingLocalNetworkHelper,
        l.onboardingLocalNetworkReason,
      ),
    };
    return Column(
      key: Key('osPrompt.${prompt.name}'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SizedBox(height: CsSpace.s8),
        Center(
          child: ExcludeSemantics(
            child: Container(
              width: 72,
              height: 72,
              decoration: BoxDecoration(
                color: t.colors.primaryContainer,
                shape: BoxShape.circle,
              ),
              child: Icon(icon, size: 36, color: t.colors.onPrimaryContainer),
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        Semantics(
          header: true,
          child: Text(title, style: t.text.title, textAlign: TextAlign.center),
        ),
        const SizedBox(height: CsSpace.s6),
        Text(
          helper,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
          textAlign: TextAlign.center,
        ),
        const SizedBox(height: CsSpace.s20),
        CsGroup(
          children: [
            CsRow(
              icon: CsIconsFill.deviceMobile,
              title: reason,
              showChevron: false,
            ),
            // The rules are Private-only (the runner's firewall_rules.h).
            if (prompt == OsPrompt.firewall)
              CsRow(
                key: const Key('osPrompt.private'),
                icon: CsIconsFill.wifiHigh,
                title: l.onboardingFirewallPrivate,
                showChevron: false,
              ),
          ],
        ),
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('osPrompt.continue'),
          label: l.commonContinue,
          onPressed: () => Navigator.of(context).pop(true),
        ),
        const SizedBox(height: CsSpace.s8),
        Center(
          child: CsButton.ghost(
            key: const Key('osPrompt.notNow'),
            label: l.onboardingAlertsNotNow,
            onPressed: () => Navigator.of(context).pop(false),
          ),
        ),
      ],
    );
  }
}

/// macOS refused "Local network": the hub sees no camera. How to turn it on,
/// in three steps named as System Settings names them, and a button to its
/// Privacy & Security page.
Future<void> showLocalNetworkOff(BuildContext context) => showCsSheet<void>(
  context,
  scrollable: true,
  builder: (_) => const LocalNetworkOffSheet(),
);

class LocalNetworkOffSheet extends StatelessWidget {
  const LocalNetworkOffSheet({super.key});

  /// System Settings → Privacy & Security. macOS 26 has no link to its Local
  /// Network list: `Privacy_LocalNetwork` (and every other name tried, v1
  /// final QA on the Mac) opens Privacy & Security at its top, so the steps
  /// name the row to open there.
  static final Uri settingsPage = Uri.parse(
    'x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork',
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final steps = [
      (CsIconsFill.gear, l.onboardingLocalNetworkStep1),
      (CsIconsFill.lockKey, l.onboardingLocalNetworkStep2),
      (CsIconsFill.toggleRight, l.onboardingLocalNetworkStep3),
    ];
    return Column(
      key: const Key('localNetwork.off'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Semantics(
          header: true,
          child: Text(
            l.onboardingLocalNetworkOffTitle,
            style: t.text.title,
            textAlign: TextAlign.center,
          ),
        ),
        const SizedBox(height: CsSpace.s6),
        Text(
          l.onboardingLocalNetworkOffHelper,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
          textAlign: TextAlign.center,
        ),
        const SizedBox(height: CsSpace.s20),
        CsGroup(
          children: [
            for (final (icon, text) in steps)
              CsRow(icon: icon, title: text, showChevron: false),
          ],
        ),
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('localNetwork.open'),
          label: l.onboardingAlertsOpenSettings,
          onPressed: () => unawaited(Links.openExternal(settingsPage)),
        ),
      ],
    );
  }
}
