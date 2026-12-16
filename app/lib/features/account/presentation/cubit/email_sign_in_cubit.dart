import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum EmailStep { email, code }

class EmailSignInState extends Equatable {
  const EmailSignInState({
    this.step = EmailStep.email,
    this.email = '',
    this.sending = false,
    this.verifying = false,
    this.canResend = false,
    this.failure,
    this.account,
  });

  final EmailStep step;
  final String email;
  final bool sending;
  final bool verifying;

  /// The cooldown after a code was sent is over.
  final bool canResend;

  /// The last call's failure, shown under the field.
  final AppFailure? failure;

  /// Set once the code was right.
  final Account? account;

  EmailSignInState copyWith({
    EmailStep? step,
    String? email,
    bool? sending,
    bool? verifying,
    bool? canResend,
    AppFailure? Function()? failure,
    Account? account,
  }) => EmailSignInState(
    step: step ?? this.step,
    email: email ?? this.email,
    sending: sending ?? this.sending,
    verifying: verifying ?? this.verifying,
    canResend: canResend ?? this.canResend,
    failure: failure == null ? this.failure : failure(),
    account: account ?? this.account,
  );

  @override
  List<Object?> get props => [
    step,
    email,
    sending,
    verifying,
    canResend,
    failure,
    account,
  ];
}

/// Sign in with an email code: the address, then the 6 digits.
class EmailSignInCubit extends Cubit<EmailSignInState> {
  EmailSignInCubit({required AccountRepository repository})
    : _repo = repository,
      super(const EmailSignInState());

  final AccountRepository _repo;
  Timer? _cooldown;

  static final _emailShape = RegExp(r'^[^@\s]+@[^@\s]+\.[^@\s]+$');

  Future<void> send(String email) async {
    final address = email.trim();
    if (state.sending) return;
    if (!_emailShape.hasMatch(address)) {
      emit(
        state.copyWith(
          failure: () => const AppFailure(
            FailureKind.invalidRequest,
            code: 'invalid_email',
          ),
        ),
      );
      return;
    }
    emit(state.copyWith(email: address, sending: true, failure: () => null));
    final r = await _repo.startEmail(address);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            step: EmailStep.code,
            sending: false,
            canResend: false,
          ),
        );
        _startCooldown(value);
      case Err(:final failure):
        emit(state.copyWith(sending: false, failure: () => failure));
    }
  }

  Future<void> resend() => send(state.email);

  Future<void> verify(String code) async {
    final digits = code.replaceAll(RegExp(r'\s'), '');
    if (state.verifying) return;
    if (!RegExp(r'^\d{6}$').hasMatch(digits)) {
      emit(
        state.copyWith(
          failure: () => const AppFailure(
            FailureKind.invalidRequest,
            code: 'invalid_code',
          ),
        ),
      );
      return;
    }
    emit(state.copyWith(verifying: true, failure: () => null));
    final out = await _repo.verifyEmail(state.email, digits);
    if (isClosed) return;
    emit(switch (out) {
      SignedIn(:final account) => state.copyWith(
        verifying: false,
        account: account,
      ),
      SignInFailed(:final failure) => state.copyWith(
        verifying: false,
        failure: () => failure,
      ),
      SignInCancelled() => state.copyWith(verifying: false),
    });
  }

  /// Back to the address (a typo).
  void changeEmail() {
    _cooldown?.cancel();
    emit(
      state.copyWith(
        step: EmailStep.email,
        failure: () => null,
        canResend: false,
      ),
    );
  }

  void _startCooldown(int seconds) {
    _cooldown?.cancel();
    _cooldown = Timer(Duration(seconds: seconds.clamp(1, 600)), () {
      if (!isClosed) emit(state.copyWith(canResend: true));
    });
  }

  @override
  Future<void> close() {
    _cooldown?.cancel();
    return super.close();
  }
}
