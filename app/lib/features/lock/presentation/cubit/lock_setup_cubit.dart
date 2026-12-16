import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum LockSetupStep { choose, confirm }

enum LockSetupEffect {
  /// Too short (a pattern under four dots).
  invalid,

  /// The second entry differed: start again.
  mismatch,
  saved,

  /// Not saved (the current PIN wasn't checked first): leave.
  refused,
}

class LockSetupState extends Equatable {
  const LockSetupState({
    required this.method,
    this.step = LockSetupStep.choose,
    this.first,
    this.saving = false,
    this.effect,
    this.effectId = 0,
  });

  final LockMethod method;
  final LockSetupStep step;

  /// The first entry, while confirming.
  final String? first;
  final bool saving;
  final LockSetupEffect? effect;
  final int effectId;

  LockSetupState copyWith({
    LockMethod? method,
    LockSetupStep? step,
    String? first,
    bool clearFirst = false,
    bool? saving,
    LockSetupEffect? effect,
  }) => LockSetupState(
    method: method ?? this.method,
    step: step ?? this.step,
    first: clearFirst ? null : first ?? this.first,
    saving: saving ?? this.saving,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [method, step, first, saving, effect, effectId];
}

/// Choosing a PIN or pattern: enter it, then again to confirm, then
/// saves it (turn the lock on, or change it).
class LockSetupCubit extends Cubit<LockSetupState> {
  LockSetupCubit({
    required LockMethod method,
    required Future<bool> Function(LockMethod method, String secret) save,
  }) : _save = save,
       super(LockSetupState(method: method));

  final Future<bool> Function(LockMethod, String) _save;

  void setMethod(LockMethod method) {
    if (state.saving || state.method == method) return;
    emit(LockSetupState(method: method, effectId: state.effectId));
  }

  Future<void> enter(String secret) async {
    if (state.saving) return;
    switch (state.step) {
      case LockSetupStep.choose:
        if (!LockSecrets.isValid(state.method, secret)) {
          emit(state.copyWith(effect: LockSetupEffect.invalid));
          return;
        }
        emit(state.copyWith(step: LockSetupStep.confirm, first: secret));
      case LockSetupStep.confirm:
        if (secret != state.first) {
          emit(
            state.copyWith(
              step: LockSetupStep.choose,
              clearFirst: true,
              effect: LockSetupEffect.mismatch,
            ),
          );
          return;
        }
        emit(state.copyWith(saving: true));
        final saved = await _save(state.method, secret);
        if (isClosed) return;
        emit(
          state.copyWith(
            saving: false,
            clearFirst: true,
            effect: saved ? LockSetupEffect.saved : LockSetupEffect.refused,
          ),
        );
    }
  }

  /// Back from confirming to choosing.
  void restart() {
    if (state.saving || state.step == LockSetupStep.choose) return;
    emit(state.copyWith(step: LockSetupStep.choose, clearFirst: true));
  }
}
