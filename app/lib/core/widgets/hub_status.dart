import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_status.dart';
import 'package:camstead/core/network/network_watch.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/intl.dart';

/// The words, colour and icon of one [HubStatus] (ADR 0121), and the
/// widgets that show it: [HubStatusDot], [HubStatusPill], [HubStatusRow],
/// the sheet ([showHubStatusSheet]) and [HubNeededRow].

/// "At home", "Away", "Can't reach": a row's value, the Cameras pill.
String hubReachShort(AppLocalizations l, HubReach r) => switch (r) {
  HubReach.home => l.linkHome,
  HubReach.vpn => l.linkVpn,
  HubReach.away => l.linkAway,
  HubReach.connecting => l.linkConnecting,
  HubReach.unreachable => l.linkCantReach,
  HubReach.signedOut => l.linkSignedOut,
};

/// "Connected at home", "Can't reach hub": a headline.
String hubReachTitle(AppLocalizations l, HubReach r) => switch (r) {
  HubReach.home => l.linkHomeTitle,
  HubReach.vpn => l.linkVpnTitle,
  HubReach.away => l.linkAwayTitle,
  HubReach.connecting => l.linkConnectingTitle,
  HubReach.unreachable => l.linkCantReachTitle,
  HubReach.signedOut => l.linkSignedOutTitle,
};

/// How it's connected, or the likely reason it isn't, in one line.
String hubReachLine(AppLocalizations l, HubReach r, HubWhy? why) =>
    switch (why) {
      HubWhy.phoneOffline => l.linkWhyPhoneOffline,
      HubWhy.homeOnly => l.linkWhyHomeOnly,
      HubWhy.hubOff => l.linkWhyHubOff,
      null => switch (r) {
        HubReach.home => l.linkWhyHome,
        HubReach.vpn => l.linkWhyVpn,
        HubReach.away => l.linkWhyAway,
        HubReach.connecting => l.linkWhyConnecting,
        // Not reached without a reason ([hubWhy] always gives one).
        HubReach.unreachable => l.linkWhyHubOff,
        HubReach.signedOut => l.linkWhySignedOut,
      },
    };

/// What to do about it, when there's something.
String? hubReachTip(AppLocalizations l, HubReach r, HubWhy? why) =>
    switch (why) {
      HubWhy.phoneOffline => l.linkTipPhoneOffline,
      HubWhy.homeOnly => l.offlineChangeAtHome,
      HubWhy.hubOff => l.linkTipHubOff,
      null => r == HubReach.signedOut ? l.linkTipSignedOut : null,
    };

/// "Last seen 5 min ago".
String hubLastSeen(
  AppLocalizations l,
  DateTime at,
  DateTime now,
  String locale,
) {
  final d = now.difference(at);
  if (d.inSeconds < 45) return l.linkSeenJustNow;
  if (d.inMinutes < 60) return l.linkSeenMinutes(d.inMinutes.clamp(1, 59));
  if (d.inHours < 6) return l.linkSeenHours(d.inHours);
  final local = at.toLocal();
  final today = now.toLocal();
  final sameDay =
      local.year == today.year &&
      local.month == today.month &&
      local.day == today.day;
  return l.linkSeenOn(
    sameDay
        ? DateFormat.jm(locale).format(local)
        : DateFormat.MMMd(locale).format(local),
  );
}

Color hubReachColor(ThemeColors c, HubReach r) => switch (r) {
  HubReach.home => c.success,
  HubReach.vpn || HubReach.away => c.primary,
  HubReach.connecting => c.warning,
  HubReach.unreachable => c.inkMuted,
  HubReach.signedOut => c.danger,
};

IconData hubReachIcon(HubReach r) => switch (r) {
  HubReach.home => CsIconsFill.house,
  HubReach.vpn => CsIconsFill.lockKey,
  HubReach.away => CsIconsFill.cloud,
  HubReach.connecting => CsIconsFill.arrowsClockwise,
  HubReach.unreachable => CsIconsFill.wifiSlash,
  HubReach.signedOut => CsIconsFill.signOut,
};

/// The status colour as a small dot.
class HubStatusDot extends StatelessWidget {
  const HubStatusDot({required this.reach, this.size = 8, super.key});

  final HubReach reach;
  final double size;

  @override
  Widget build(BuildContext context) => AnimatedContainer(
    duration: CsMotion.of(context, CsMotion.base),
    width: size,
    height: size,
    decoration: BoxDecoration(
      color: hubReachColor(context.cs.colors, reach),
      shape: BoxShape.circle,
    ),
  );
}

/// Builds [builder] with [hub]'s status, again whenever it changes. "Last
/// seen" moves on each minute while the hub can't be reached.
class HubStatusBuilder extends StatefulWidget {
  const HubStatusBuilder({required this.hub, required this.builder, super.key});

  /// Null: no hub, so no status.
  final HubRepository? hub;
  final Widget Function(BuildContext context, HubStatus? status) builder;

  @override
  State<HubStatusBuilder> createState() => _HubStatusBuilderState();
}

class _HubStatusBuilderState extends State<HubStatusBuilder> {
  StreamSubscription<HubUpdate>? _sub;
  Timer? _tick;
  HubStatus? _status;

  @override
  void initState() {
    super.initState();
    _listen();
  }

  @override
  void didUpdateWidget(HubStatusBuilder old) {
    super.didUpdateWidget(old);
    if (old.hub != widget.hub) _listen();
  }

  void _listen() {
    unawaited(_sub?.cancel());
    final hub = widget.hub;
    _status = hub == null ? null : HubStatus.of(hub);
    _sub = hub?.updates.listen((u) {
      // The route changes with the link, last seen with it or a read.
      if (u is! LinkChanged && u is! StaleChanged && u is! ReadsRefreshed) {
        return;
      }
      final next = HubStatus.of(hub);
      if (next != _status && mounted) setState(() => _status = next);
    });
  }

  @override
  void dispose() {
    unawaited(_sub?.cancel());
    _tick?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (_status?.reach == HubReach.unreachable) {
      _tick ??= Timer.periodic(const Duration(minutes: 1), (_) {
        if (mounted) setState(() {});
      });
    } else {
      _tick?.cancel();
      _tick = null;
    }
    return widget.builder(context, _status);
  }
}

/// The Cameras header's status: says when the hub isn't connected, and
/// quietly when it's reached away from home (the cloud route). Taps open
/// [showHubStatusSheet]. Nothing at home or through a VPN.
class HubStatusPill extends StatelessWidget {
  const HubStatusPill({required this.status, this.onTap, super.key});

  final HubStatus? status;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final reach = status?.reach;
    final shown =
        reach != null && reach != HubReach.home && reach != HubReach.vpn;
    final quiet = reach == HubReach.away;
    return AnimatedSwitcher(
      duration: CsMotion.of(context, CsMotion.base),
      transitionBuilder: (child, a) => FadeTransition(
        opacity: a,
        child: ScaleTransition(scale: a, child: child),
      ),
      child: !shown
          ? const SizedBox.shrink()
          : KeyedSubtree(
              key: ValueKey(reach),
              child: CsPressable(
                key: const Key('hub.statusPill'),
                onTap: onTap,
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: CsSpace.s8,
                    vertical: CsSpace.s2,
                  ),
                  decoration: BoxDecoration(
                    color: quiet
                        ? c.surfaceRaised.withValues(alpha: 0)
                        : c.surfaceRaised.withValues(alpha: 0.9),
                    borderRadius: t.radii.pillBr,
                    border: Border.all(
                      color: quiet ? c.line.withValues(alpha: 0) : c.line,
                    ),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      HubStatusDot(reach: reach, size: 7),
                      const SizedBox(width: CsSpace.s6),
                      Text(
                        hubReachShort(l, reach),
                        style: t.text.caption.copyWith(
                          color: quiet ? c.inkMuted : c.ink,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
    );
  }
}

/// Settings → Hub's first row: how the hub is connected, or "Can't reach
/// hub" with when it was last seen. Taps open [showHubStatusSheet].
class HubStatusRow extends StatelessWidget {
  const HubStatusRow({required this.hub, super.key});

  final HubRepository hub;

  @override
  Widget build(BuildContext context) => HubStatusBuilder(
    hub: hub,
    builder: (context, status) {
      if (status == null) return const SizedBox.shrink();
      final l = context.l10n;
      final seen = status.lastSeen;
      return Padding(
        padding: const EdgeInsets.only(bottom: CsSpace.s16),
        child: CsGroup(
          children: [
            CsRow(
              key: const Key('hub.status'),
              icon: hubReachIcon(status.reach),
              title: hubReachTitle(l, status.reach),
              subtitle: status.reach == HubReach.unreachable && seen != null
                  ? hubLastSeen(
                      l,
                      seen,
                      GetIt.I<AppClock>().now(),
                      Localizations.localeOf(context).toString(),
                    )
                  : hubReachLine(l, status.reach, null),
              trailing: HubStatusDot(reach: status.reach),
              onTap: () => unawaited(showHubStatusSheet(context, hub)),
            ),
          ],
        ),
      );
    },
  );
}

/// A setting that only works while the hub answers, while it doesn't:
/// dimmed with "Needs the hub" instead of gone. Taps say why.
class HubNeededRow extends StatelessWidget {
  const HubNeededRow({
    required this.hub,
    required this.icon,
    required this.title,
    super.key,
  });

  final HubRepository hub;
  final IconData icon;
  final String title;

  @override
  Widget build(BuildContext context) => CsRow(
    icon: icon,
    title: title,
    subtitle: context.l10n.linkNeedsHub,
    dimmed: true,
    onTap: () => unawaited(showHubStatusSheet(context, hub)),
  );
}

/// The status, the likely reason and what to do (Try again; "Change this
/// on your home Wi-Fi"). Nothing for the demo or the hub inside this app.
Future<void> showHubStatusSheet(BuildContext context, HubRepository hub) {
  if (HubStatus.of(hub) == null) return Future.value();
  return showCsSheet<void>(context, builder: (_) => HubStatusSheet(hub: hub));
}

/// [showHubStatusSheet]'s content, live: it follows the status while open.
class HubStatusSheet extends StatefulWidget {
  const HubStatusSheet({required this.hub, super.key});

  final HubRepository hub;

  @override
  State<HubStatusSheet> createState() => _HubStatusSheetState();
}

class _HubStatusSheetState extends State<HubStatusSheet> {
  CloudMode? _cloud;
  var _retrying = false;

  @override
  void initState() {
    super.initState();
    unawaited(_readCloud());
  }

  /// The away setting this phone saved: Home only explains why the hub
  /// isn't reached away from home.
  Future<void> _readCloud() async {
    if (widget.hub.link == HubLink.online) return;
    final r = await widget.hub.cloudSettings();
    if (r case Ok(:final value) when mounted) {
      setState(() => _cloud = value.mode);
    }
  }

  Future<void> _retry() async {
    setState(() => _retrying = true);
    widget.hub.nudge();
    await widget.hub.hub();
    await _readCloud();
    if (mounted) setState(() => _retrying = false);
  }

  @override
  Widget build(BuildContext context) => HubStatusBuilder(
    hub: widget.hub,
    builder: (context, status) {
      if (status == null) return const SizedBox.shrink();
      return HubStatusBody(
        status: status,
        why: hubWhy(status.reach, network: phoneNetworkNow(), cloud: _cloud),
        now: GetIt.I<AppClock>().now(),
        retrying: _retrying,
        onRetry: () => unawaited(_retry()),
      );
    },
  );
}

/// The sheet's look, for any status: headline with its dot, last seen,
/// the reason, the tip and Try again while it isn't connected.
class HubStatusBody extends StatelessWidget {
  const HubStatusBody({
    required this.status,
    required this.why,
    required this.now,
    required this.onRetry,
    this.retrying = false,
    super.key,
  });

  final HubStatus status;
  final HubWhy? why;
  final DateTime now;
  final VoidCallback onRetry;
  final bool retrying;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final reach = status.reach;
    final seen = status.lastSeen;
    final tip = hubReachTip(l, reach, why);
    final retry = !reach.connected && reach != HubReach.signedOut;
    return Column(
      key: const Key('hub.statusSheet'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            HubStatusDot(reach: reach, size: 10),
            const SizedBox(width: CsSpace.s12),
            Expanded(
              child: Semantics(
                header: true,
                child: Text(hubReachTitle(l, reach), style: t.text.title),
              ),
            ),
          ],
        ),
        if (reach == HubReach.unreachable && seen != null) ...[
          const SizedBox(height: CsSpace.s4),
          Text(
            hubLastSeen(
              l,
              seen,
              now,
              Localizations.localeOf(context).toString(),
            ),
            key: const Key('hub.statusSeen'),
            style: t.text.caption,
          ),
        ],
        const SizedBox(height: CsSpace.s16),
        Text(
          hubReachLine(l, reach, why),
          key: const Key('hub.statusWhy'),
          style: t.text.body.copyWith(color: c.ink),
        ),
        if (tip != null) ...[
          const SizedBox(height: CsSpace.s4),
          Text(
            tip,
            key: const Key('hub.statusTip'),
            style: t.text.body.copyWith(color: c.inkMuted),
          ),
        ],
        if (retry) ...[
          const SizedBox(height: CsSpace.s24),
          CsButton(
            key: const Key('hub.statusRetry'),
            label: l.offlineTryAgain,
            icon: CsIconsBold.arrowsClockwise,
            loading: retrying,
            onPressed: onRetry,
          ),
        ],
      ],
    );
  }
}

/// The phone's network now, when the app watches it.
PhoneNetwork? phoneNetworkNow() => GetIt.I.isRegistered<NetworkWatch>()
    ? GetIt.I<NetworkWatch>().network.value
    : null;
