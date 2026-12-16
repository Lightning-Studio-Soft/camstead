import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_check.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

/// "Enter current PIN" before turning the lock off or changing it. Pops
/// true when it was right.
class LockVerifyScreen extends StatelessWidget {
  const LockVerifyScreen({super.key});

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: const CsAppBar(),
    body: SafeArea(
      top: false,
      child: CsMaxWidth(
        maxWidth: CsLayout.maxFocused,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(
            CsSpace.screen,
            0,
            CsSpace.screen,
            CsSpace.s24,
          ),
          child: LockCheck(unlock: false, onVerified: () => context.pop(true)),
        ),
      ),
    ),
  );
}
