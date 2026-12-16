import 'package:camstead/core/push/ring_sound.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What the sheet says once (a toast).
enum RingSoundEffect { trimmed, unsupported, failed }

/// Which sound the preview is playing.
enum RingPreview { none, standard, custom }

class RingSoundState extends Equatable {
  const RingSoundState({
    this.loading = true,
    this.sound,
    this.busy = false,
    this.playing = RingPreview.none,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// The picked file; null: Default.
  final RingSound? sound;

  /// Making a picked file into the sound.
  final bool busy;
  final RingPreview playing;
  final RingSoundEffect? effect;
  final int effectId;

  RingSoundState copyWith({
    bool? loading,
    RingSound? Function()? sound,
    bool? busy,
    RingPreview? playing,
    RingSoundEffect? effect,
    bool keepEffect = false,
    int? effectId,
  }) => RingSoundState(
    loading: loading ?? this.loading,
    sound: sound != null ? sound() : this.sound,
    busy: busy ?? this.busy,
    playing: playing ?? this.playing,
    effect: effect ?? (keepEffect ? this.effect : null),
    effectId: effectId ?? this.effectId,
  );

  @override
  List<Object?> get props => [loading, sound, busy, playing, effect, effectId];
}

/// Settings → Alerts → Ring sound (ADR 0119): Default or a file,
/// with a preview on this phone. Nothing leaves the phone.
class RingSoundCubit extends Cubit<RingSoundState> {
  RingSoundCubit(this._sounds, this._picker) : super(const RingSoundState());

  final RingSounds _sounds;
  final SoundFilePicker _picker;

  Future<void> load() async {
    final sound = await _sounds.current();
    if (isClosed) return;
    emit(state.copyWith(loading: false, sound: () => sound));
  }

  Future<void> useDefault() async {
    if (state.busy || state.sound == null) return;
    await _stop();
    await _sounds.useDefault();
    if (isClosed) return;
    emit(state.copyWith(sound: () => null));
  }

  /// Picks a file and makes it the sound; a longer one keeps its start.
  Future<void> choose() async {
    if (state.busy) return;
    await _stop();
    final PickedSound? picked;
    try {
      picked = await _picker.pick();
    } on Object {
      if (!isClosed) _say(RingSoundEffect.failed);
      return;
    }
    if (picked == null || isClosed) return;
    emit(state.copyWith(busy: true));
    final outcome = await _sounds.choose(picked);
    final sound = await _sounds.current();
    if (isClosed) return;
    emit(state.copyWith(busy: false, sound: () => sound));
    switch (outcome) {
      case RingSoundOutcome.chosen:
        break;
      case RingSoundOutcome.trimmed:
        _say(RingSoundEffect.trimmed);
      case RingSoundOutcome.unsupported:
        _say(RingSoundEffect.unsupported);
      case RingSoundOutcome.failed:
        _say(RingSoundEffect.failed);
    }
  }

  /// Plays [which], or stops it when it's already playing.
  Future<void> preview(RingPreview which) async {
    if (which == RingPreview.none || state.playing == which) {
      await _stop();
      return;
    }
    final sound = which == RingPreview.custom ? state.sound : null;
    if (which == RingPreview.custom && sound == null) return;
    emit(state.copyWith(playing: which));
    try {
      await _sounds.preview(sound);
    } on Object {
      if (!isClosed) emit(state.copyWith(playing: RingPreview.none));
    }
  }

  Future<void> _stop() async {
    if (state.playing == RingPreview.none) return;
    try {
      await _sounds.stopPreview();
    } on Object {
      // Nothing left to stop.
    }
    if (!isClosed) emit(state.copyWith(playing: RingPreview.none));
  }

  void _say(RingSoundEffect effect) =>
      emit(state.copyWith(effect: effect, effectId: state.effectId + 1));

  @override
  Future<void> close() async {
    if (state.playing != RingPreview.none) {
      try {
        await _sounds.stopPreview();
      } on Object {
        // Closing anyway.
      }
    }
    await super.close();
  }
}
