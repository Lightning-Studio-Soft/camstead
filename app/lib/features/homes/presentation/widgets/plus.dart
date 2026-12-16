import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// The registered [PlusGate], or one that only repeats what the hub and
/// the cloud said.
PlusGate plusGate() =>
    GetIt.I.isRegistered<PlusGate>() ? GetIt.I<PlusGate>() : const PlusGate();

/// "Get Plus", where the build offers it ([PlusGate.open]); nothing
/// otherwise.
class GetPlusButton extends StatelessWidget {
  const GetPlusButton({required this.buttonKey, super.key});

  final Key buttonKey;

  @override
  Widget build(BuildContext context) {
    final open = plusGate().open;
    if (open == null) return const SizedBox.shrink();
    return Center(
      child: CsButton.ghost(
        key: buttonKey,
        label: context.l10n.homesGetPlus,
        icon: CsIconsFill.sparkle,
        onPressed: () => open(context),
      ),
    );
  }
}
