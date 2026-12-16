import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What a write ended with, shown once (`effect` + `effectId`).
enum AdminEffect {
  saved,
  changed,
  failed,
  secured,
  synced,
  checked,
  installing,
  restarting,
  reset,
  userAdded,
  passwordSaved,
  userDeleted,
  following,
}

/// One administration page's state: what the camera has, the write that's
/// out, and the last failure.
class AdminState<T> extends Equatable {
  const AdminState({
    this.loading = true,
    this.value,
    this.busy = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final T? value;

  /// A write is out: controls wait.
  final bool busy;
  final AppFailure? failure;
  final AdminEffect? effect;
  final int effectId;

  /// The camera has nothing of the kind here.
  bool get unsupported =>
      value == null && failure?.kind == FailureKind.unsupported;

  @override
  List<Object?> get props => [loading, value, busy, failure, effect, effectId];
}

/// The pattern of every administration page: load, then writes that show
/// as busy until the hub answers. A failed write reloads (the camera may
/// have taken part of it) and is never repeated.
abstract class AdminCubit<T> extends Cubit<AdminState<T>> {
  AdminCubit(this.hub, this.cameraId) : super(AdminState<T>());

  final HubRepository hub;
  final String cameraId;

  /// Only the owner changes a camera's administration (the hub agrees).
  bool get canEdit => hub.role == HubRole.owner;

  Future<Result<T>> read();

  Future<void> load() async {
    if (state.busy) return;
    final r = await read();
    if (isClosed) return;
    emit(
      AdminState<T>(
        loading: false,
        value: r.valueOrNull ?? state.value,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  /// Runs [call]; on success shows [done] and the value [apply] gives (or
  /// reads again). Returns whether it worked.
  Future<bool> write<R>(
    Future<Result<R>> Function() call, {
    required AdminEffect done,
    T? Function(R result)? apply,
  }) async {
    if (state.busy || state.loading || !canEdit) return false;
    emit(
      AdminState<T>(
        loading: false,
        value: state.value,
        busy: true,
        effectId: state.effectId,
      ),
    );
    final r = await call();
    if (isClosed) return false;
    if (r case Ok(:final value)) {
      final next = apply?.call(value) ?? (await read()).valueOrNull;
      if (isClosed) return false;
      emit(
        AdminState<T>(
          loading: false,
          value: next ?? state.value,
          effect: done,
          effectId: state.effectId + 1,
        ),
      );
      return true;
    }
    final failure = r.failureOrNull!;
    final fresh = await read();
    if (isClosed) return false;
    emit(
      AdminState<T>(
        loading: false,
        value: fresh.valueOrNull ?? state.value,
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? AdminEffect.changed
            : AdminEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
    return false;
  }
}
