import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What a write ended with, shown once (`effect` + `effectId`).
enum CardEffect {
  saved,

  /// `setting_changed`: another card, or its settings changed; reloaded.
  changed,
  failed,
  formatted,

  /// No answer to the format: it may still be formatting. Reloaded, never
  /// repeated.
  formatUnanswered,
}

class CardViewState extends Equatable {
  const CardViewState({
    this.loading = true,
    this.card,
    this.pending,
    this.formatting = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final CameraCard? card;

  /// The settings write that's out: shown until the hub answers.
  final CardPatch? pending;

  /// The format is out (minutes).
  final bool formatting;
  final AppFailure? failure;
  final CardEffect? effect;
  final int effectId;

  bool get busy => pending != null || formatting;

  /// No card slot of its own.
  bool get unsupported =>
      card == null && failure?.kind == FailureKind.unsupported;

  /// As the screen shows it: with the write that's out.
  CameraCard? get view {
    final c = card;
    final p = pending;
    return c == null || p == null ? c : c.applied(p);
  }

  @override
  List<Object?> get props => [
    loading,
    card,
    pending,
    formatting,
    failure,
    effect,
    effectId,
  ];
}

/// Camera settings → Camera's card: its state and space, what it does when
/// full, and a format (the owner's, asked twice on the screen). A failed
/// write reloads and is never repeated, a format above all.
class CardCubit extends Cubit<CardViewState> {
  CardCubit(this.hub, this.cameraId) : super(const CardViewState());

  final HubRepository hub;
  final String cameraId;

  /// Owners and admins change the settings.
  bool get canEdit => hub.role.manages;

  /// Only the owner formats (the hub agrees).
  bool get canFormat => hub.role == HubRole.owner;

  Future<void> load() async {
    if (state.busy) return;
    final r = await hub.cameraCard(cameraId);
    if (isClosed) return;
    emit(
      CardViewState(
        loading: false,
        card: r.valueOrNull,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  Future<void> setOverwrite({required bool on}) async {
    final c = state.card;
    if (c == null || state.busy || state.loading || !canEdit) return;
    if (c.overwrite == null || c.overwrite == on) return;
    final patch = CardPatch(revision: c.revision, overwrite: on);
    emit(
      CardViewState(
        loading: false,
        card: c,
        pending: patch,
        effectId: state.effectId,
      ),
    );
    final r = await hub.setCameraCard(cameraId, patch);
    if (isClosed) return;
    if (r.valueOrNull case final next?) {
      emit(
        CardViewState(
          loading: false,
          card: next,
          effect: CardEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final failure = r.failureOrNull!;
    final fresh = await hub.cameraCard(cameraId);
    if (isClosed) return;
    emit(
      CardViewState(
        loading: false,
        card: fresh.valueOrNull ?? c,
        failure: failure,
        effect: _changed(failure) ? CardEffect.changed : CardEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }

  /// Formats the card the owner saw (its revision). Whatever the answer,
  /// it's sent once.
  Future<void> format() async {
    final c = state.card;
    if (c == null || state.busy || state.loading || !canFormat) return;
    if (c.state == CardState.none) return;
    emit(
      CardViewState(
        loading: false,
        card: c,
        formatting: true,
        effectId: state.effectId,
      ),
    );
    final r = await hub.formatCameraCard(
      cameraId,
      FormatRequest(revision: c.revision),
    );
    if (isClosed) return;
    if (r.valueOrNull case final next?) {
      emit(
        CardViewState(
          loading: false,
          card: next,
          effect: CardEffect.formatted,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final failure = r.failureOrNull!;
    // What the card is now: read, never formatted again.
    final fresh = await hub.cameraCard(cameraId);
    if (isClosed) return;
    emit(
      CardViewState(
        loading: false,
        // A card that didn't answer isn't shown as it was before.
        card: fresh.valueOrNull,
        failure: failure,
        effect: switch (failure) {
          _ when _changed(failure) => CardEffect.changed,
          _ when _unanswered(failure) => CardEffect.formatUnanswered,
          _ => CardEffect.failed,
        },
        effectId: state.effectId + 1,
      ),
    );
  }

  static bool _changed(AppFailure f) => f.code == 'setting_changed';

  /// The camera (or the hub) didn't answer: the format may have started.
  static bool _unanswered(AppFailure f) =>
      f.code == 'camera_offline' ||
      f.kind == FailureKind.cameraOffline ||
      f.kind == FailureKind.offline;
}
