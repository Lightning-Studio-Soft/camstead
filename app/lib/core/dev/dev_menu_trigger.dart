import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Wrap the version label: 7 taps within 3 s open the dev menu (only when
/// `Env.devMenu`).
class DevMenuTrigger extends StatefulWidget {
  const DevMenuTrigger({required this.child, super.key});
  final Widget child;

  @override
  State<DevMenuTrigger> createState() => _DevMenuTriggerState();
}

class _DevMenuTriggerState extends State<DevMenuTrigger> {
  final _taps = <DateTime>[];

  void _tap() {
    if (!GetIt.I<Env>().devMenu) return;
    final now = GetIt.I<AppClock>().now();
    _taps
      ..add(now)
      ..removeWhere((t) => now.difference(t) > const Duration(seconds: 3));
    if (_taps.length >= 7) {
      _taps.clear();
      unawaited(context.push(AppRoutes.devMenu));
    }
  }

  @override
  Widget build(BuildContext context) => GestureDetector(
    behavior: HitTestBehavior.opaque,
    onTap: _tap,
    child: widget.child,
  );
}
