import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/email_sign_in_cubit.dart';
import 'package:camstead/features/account/presentation/widgets/account_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Sign in with an email code: the address, then the 6 digits. Pops true
/// once signed in.
class EmailSignInScreen extends StatelessWidget {
  const EmailSignInScreen({super.key});

  @override
  Widget build(BuildContext context) => MultiBlocProvider(
    providers: [
      BlocProvider.value(value: GetIt.I<AccountCubit>()),
      BlocProvider(create: (_) => EmailSignInCubit(repository: GetIt.I())),
    ],
    child: const EmailSignInView(),
  );
}

/// The screen under an [AccountCubit] and an [EmailSignInCubit] from the
/// context.
@visibleForTesting
class EmailSignInView extends StatefulWidget {
  const EmailSignInView({super.key});

  @override
  State<EmailSignInView> createState() => _EmailSignInViewState();
}

class _EmailSignInViewState extends State<EmailSignInView> {
  final _email = TextEditingController();
  final _code = TextEditingController();

  @override
  void dispose() {
    _email.dispose();
    _code.dispose();
    super.dispose();
  }

  void _signedIn(EmailSignInState s) {
    final l = context.l10n;
    final account = s.account;
    if (account == null) return;
    unawaited(context.read<AccountCubit>().signedIn(account));
    CsToast.show(context, l.accountSignedIn, kind: CsToastKind.success);
    Navigator.of(context).pop(true);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return BlocConsumer<EmailSignInCubit, EmailSignInState>(
      listenWhen: (a, b) => a.account == null && b.account != null,
      listener: (context, s) => _signedIn(s),
      builder: (context, s) {
        final cubit = context.read<EmailSignInCubit>();
        final code = s.step == EmailStep.code;
        final error = s.failure == null
            ? null
            : accountFailureText(l, s.failure!);
        return Scaffold(
          appBar: const CsAppBar(),
          body: ListView(
            key: const Key('email.list'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                CsSpace.s40,
              ),
            ),
            children: [
              AnimatedSwitcher(
                duration: CsMotion.of(context, CsMotion.base),
                child: Column(
                  key: ValueKey(s.step),
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Text(
                      code ? l.accountCodeTitle : l.accountEmailTitle,
                      style: t.text.title,
                    ),
                    if (code) ...[
                      const SizedBox(height: CsSpace.s4),
                      Text(
                        l.accountCodeSent(s.email),
                        key: const Key('email.sentTo'),
                        style: t.text.body.copyWith(color: t.colors.inkMuted),
                      ),
                    ],
                    const SizedBox(height: CsSpace.s24),
                    if (!code)
                      TextField(
                        key: const Key('email.address'),
                        controller: _email,
                        keyboardType: TextInputType.emailAddress,
                        autofillHints: const [AutofillHints.email],
                        autocorrect: false,
                        enableSuggestions: false,
                        autofocus: true,
                        textInputAction: TextInputAction.send,
                        decoration: InputDecoration(
                          labelText: l.accountEmailLabel,
                          hintText: l.accountEmailHint,
                          errorText: error,
                        ),
                        onSubmitted: (v) => unawaited(cubit.send(v)),
                      )
                    else
                      TextField(
                        key: const Key('email.code'),
                        controller: _code,
                        keyboardType: TextInputType.number,
                        autofillHints: const [AutofillHints.oneTimeCode],
                        inputFormatters: [
                          FilteringTextInputFormatter.digitsOnly,
                          LengthLimitingTextInputFormatter(6),
                        ],
                        autofocus: true,
                        textInputAction: TextInputAction.done,
                        style: t.text.title.copyWith(letterSpacing: 6),
                        decoration: InputDecoration(
                          labelText: l.accountCodeLabel,
                          errorText: error,
                        ),
                        onChanged: (v) {
                          if (v.length == 6) unawaited(cubit.verify(v));
                        },
                        onSubmitted: (v) => unawaited(cubit.verify(v)),
                      ),
                    const SizedBox(height: CsSpace.s20),
                    if (!code)
                      CsButton(
                        key: const Key('email.send'),
                        label: l.accountSendCode,
                        loading: s.sending,
                        onPressed: () => unawaited(cubit.send(_email.text)),
                      )
                    else ...[
                      CsButton(
                        key: const Key('email.verify'),
                        label: l.accountVerify,
                        loading: s.verifying,
                        onPressed: () => unawaited(cubit.verify(_code.text)),
                      ),
                      const SizedBox(height: CsSpace.s12),
                      Wrap(
                        alignment: WrapAlignment.center,
                        children: [
                          CsButton.ghost(
                            key: const Key('email.resend'),
                            label: l.accountResend,
                            loading: s.sending,
                            onPressed: s.canResend
                                ? () {
                                    _code.clear();
                                    unawaited(cubit.resend());
                                  }
                                : null,
                          ),
                          CsButton.ghost(
                            key: const Key('email.change'),
                            label: l.accountChangeEmail,
                            onPressed: () {
                              _code.clear();
                              cubit.changeEmail();
                            },
                          ),
                        ],
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}
