import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/intl.dart';

/// "Offline · updated 5 min ago" for a screen showing this phone's copy of
/// the hub's reads while the hub doesn't answer (ADR 0120).
String offlineUpdated(
  AppLocalizations l,
  DateTime since,
  DateTime now,
  String locale,
) {
  final d = now.difference(since);
  if (d.inSeconds < 45) return l.offlineUpdatedJustNow;
  if (d.inMinutes < 60) {
    return l.offlineUpdatedMinutes(d.inMinutes.clamp(1, 59));
  }
  if (d.inHours < 6) return l.offlineUpdatedHours(d.inHours);
  final local = since.toLocal();
  final today = now.toLocal();
  final sameDay =
      local.year == today.year &&
      local.month == today.month &&
      local.day == today.day;
  return l.offlineUpdatedOn(
    sameDay
        ? DateFormat.jm(locale).format(local)
        : DateFormat.MMMd(locale).format(local),
  );
}

/// The one-line status over a screen whose data is this phone's copy
/// because the hub doesn't answer: "Offline · updated 5 min ago".
class HubStaleLine extends StatelessWidget {
  const HubStaleLine({required this.since, super.key});

  /// When the oldest data shown was fresh.
  final DateTime since;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final now = GetIt.I<AppClock>().now();
    final locale = Localizations.localeOf(context).toString();
    return CsNotice(
      offlineUpdated(l, since, now, locale),
      icon: CsIcons.wifiSlash,
      key: const Key('hub.staleLine'),
    );
  }
}

/// [HubStaleLine] while [hub] says screens show its kept reads
/// ([HubRepository.staleSince]); nothing otherwise. The age moves on each
/// minute.
class HubStaleNotice extends StatefulWidget {
  const HubStaleNotice({required this.hub, super.key});

  final HubRepository hub;

  @override
  State<HubStaleNotice> createState() => _HubStaleNoticeState();
}

class _HubStaleNoticeState extends State<HubStaleNotice> {
  StreamSubscription<HubUpdate>? _sub;
  Timer? _tick;

  @override
  void initState() {
    super.initState();
    _listen();
  }

  @override
  void didUpdateWidget(HubStaleNotice old) {
    super.didUpdateWidget(old);
    if (old.hub != widget.hub) _listen();
  }

  void _listen() {
    unawaited(_sub?.cancel());
    _sub = widget.hub.updates.listen((u) {
      if (u is StaleChanged && mounted) setState(() {});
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
    final since = widget.hub.staleSince;
    if (since == null) {
      _tick?.cancel();
      _tick = null;
      return const SizedBox.shrink();
    }
    _tick ??= Timer.periodic(const Duration(minutes: 1), (_) {
      if (mounted) setState(() {});
    });
    return HubStaleLine(since: since);
  }
}

/// The hub doesn't answer and this phone kept nothing to show: says so,
/// with Try again (rule 1: never a spinner that doesn't end).
class HubOfflineState extends StatelessWidget {
  const HubOfflineState({required this.onRetry, super.key});

  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsEmptyState(
      key: const Key('hub.offlineState'),
      icon: CsIcons.wifiSlash,
      title: phoneOnlyActive() ? l.offlineTitlePhone : l.offlineTitle,
      actionLabel: l.offlineTryAgain,
      actionKey: const Key('hub.offlineRetry'),
      onAction: onRetry,
    );
  }
}
