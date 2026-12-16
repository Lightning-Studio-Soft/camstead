import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/homes/presentation/cubit/claim_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// What the person chose in the claim sheet: take the camera over after a
/// reset, with the password typed (usually none).
class TakeOverChoice {
  const TakeOverChoice(this.password);
  final String password;
}

/// "Belongs to another home" (contracts/homes.md §3): ask its owner to join,
/// or take it over after a factory reset. Resolves to a [TakeOverChoice]
/// when the person reset it and wants to add it again.
Future<TakeOverChoice?> showClaimSheet(
  BuildContext context,
  ClaimDetail claim,
) => showCsSheet<TakeOverChoice>(
  context,
  scrollable: true,
  builder: (_) => BlocProvider(
    create: (_) => GetIt.I<ClaimCubit>(),
    child: ClaimSheet(claim: claim),
  ),
);

/// The sheet's content under a [ClaimCubit]; [resetting] starts on the
/// reset steps (goldens).
class ClaimSheet extends StatefulWidget {
  const ClaimSheet({required this.claim, this.resetting = false, super.key});

  final ClaimDetail claim;
  final bool resetting;

  @override
  State<ClaimSheet> createState() => _ClaimSheetState();
}

class _ClaimSheetState extends State<ClaimSheet> {
  late bool _resetting = widget.resetting;
  final _password = TextEditingController();

  @override
  void dispose() {
    _password.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocConsumer<ClaimCubit, ClaimState>(
      listenWhen: (a, b) => a.status != b.status,
      listener: (context, s) {
        switch (s.status) {
          case ClaimStatus.sent:
            CsToast.show(
              context,
              l.homesRequestSent,
              kind: CsToastKind.success,
            );
            Navigator.of(context).pop();
          case ClaimStatus.failed:
            showFailure(context, s.failure);
          case ClaimStatus.idle ||
              ClaimStatus.asking ||
              ClaimStatus.needsSignIn:
            break;
        }
      },
      builder: (context, s) => AnimatedSwitcher(
        duration: CsMotion.of(context, CsMotion.base),
        child: _resetting
            ? _ResetSteps(
                key: const Key('claim.steps'),
                password: _password,
                onAdd: () =>
                    Navigator.of(context).pop(TakeOverChoice(_password.text)),
              )
            : _Choose(
                key: const Key('claim.choose'),
                state: s,
                onAsk: () => unawaited(
                  context.read<ClaimCubit>().askToJoin(widget.claim),
                ),
                onTakeOver: () => setState(() => _resetting = true),
              ),
      ),
    );
  }
}

class _Choose extends StatelessWidget {
  const _Choose({
    required this.state,
    required this.onAsk,
    required this.onTakeOver,
    super.key,
  });

  final ClaimState state;
  final VoidCallback onAsk;
  final VoidCallback onTakeOver;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final signIn = state.status == ClaimStatus.needsSignIn;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Center(
          child: Container(
            width: 64,
            height: 64,
            decoration: BoxDecoration(
              color: t.colors.primaryContainer,
              shape: BoxShape.circle,
            ),
            child: Icon(
              CsIconsFill.lockKey,
              size: 30,
              color: t.colors.onPrimaryContainer,
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        Text(
          l.homesClaimTitle,
          key: const Key('claim.title'),
          style: t.text.title,
          textAlign: TextAlign.center,
        ),
        const SizedBox(height: CsSpace.s4),
        Text(
          signIn ? l.homesSignInFirst : l.homesClaimHelper,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
          textAlign: TextAlign.center,
        ),
        const SizedBox(height: CsSpace.s24),
        if (signIn)
          CsButton(
            key: const Key('claim.signIn'),
            label: l.homesSignIn,
            icon: CsIconsFill.userCircle,
            onPressed: () {
              Navigator.of(context).pop();
              unawaited(GetIt.I<GoRouter>().push(AccountPaths.account));
            },
          )
        else
          CsButton(
            key: const Key('claim.ask'),
            label: l.homesAskOwner,
            icon: CsIconsFill.userPlus,
            loading: state.status == ClaimStatus.asking,
            onPressed: onAsk,
          ),
        const SizedBox(height: CsSpace.s12),
        CsButton.secondary(
          key: const Key('claim.takeOver'),
          label: l.homesTakeOver,
          icon: CsIconsFill.arrowsClockwise,
          onPressed: state.status == ClaimStatus.asking ? null : onTakeOver,
        ),
      ],
    );
  }
}

class _ResetSteps extends StatelessWidget {
  const _ResetSteps({required this.password, required this.onAdd, super.key});

  final TextEditingController password;
  final VoidCallback onAdd;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    Widget step(int n, String text) => Padding(
      padding: const EdgeInsets.symmetric(vertical: CsSpace.s6),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 28,
            height: 28,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: t.colors.primaryContainer,
              shape: BoxShape.circle,
            ),
            child: Text(
              '$n',
              style: t.text.label.copyWith(color: t.colors.onPrimaryContainer),
            ),
          ),
          const SizedBox(width: CsSpace.s12),
          Expanded(child: Text(text, style: t.text.body)),
        ],
      ),
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(l.homesTakeOverTitle, style: t.text.title),
        const SizedBox(height: CsSpace.s12),
        step(1, l.homesTakeOverStep1),
        step(2, l.homesTakeOverStep2),
        const SizedBox(height: CsSpace.s16),
        TextField(
          key: const Key('claim.password'),
          controller: password,
          obscureText: true,
          autocorrect: false,
          enableSuggestions: false,
          decoration: InputDecoration(labelText: l.homesPasswordIfSet),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('claim.addAgain'),
          label: l.homesAddAgain,
          onPressed: onAdd,
        ),
      ],
    );
  }
}
