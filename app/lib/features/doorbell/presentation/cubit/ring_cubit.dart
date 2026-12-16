import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// A doorbell ringing on a hub (ADR 0023).
class DoorbellRing extends Equatable {
  const DoorbellRing({
    required this.hubId,
    required this.event,
    required this.cameraName,
    this.quiet = false,
  });

  final String hubId;
  final HubEvent event;
  final String cameraName;

  /// In this phone's quiet hours: shown without a sound or a buzz.
  final bool quiet;

  String get cameraId => event.cameraId;

  @override
  List<Object?> get props => [hubId, event, cameraName, quiet];
}

enum RingEffect {
  /// Open the ring's camera to answer it ([RingState.answered]).
  answer,
}

class RingState extends Equatable {
  const RingState({
    this.ring,
    this.picture,
    this.answered,
    this.effect,
    this.effectId = 0,
  });

  /// The ring on screen (none: the sheet is hidden).
  final DoorbellRing? ring;

  /// What the camera sees now, once it came.
  final Uint8List? picture;

  /// The last ring answered: its camera opens ([RingEffect.answer]).
  final DoorbellRing? answered;
  final RingEffect? effect;
  final int effectId;

  @override
  List<Object?> get props => [
    ring,
    picture?.length,
    answered,
    effect,
    effectId,
  ];
}

/// The in-app ring sheet (ADR 0023): while the app is open, a ring on the
/// active hub (its live updates; the hub already applied this phone's
/// notification settings and the ring limit) shows a sheet with Answer and
/// Dismiss. Answering or dismissing it also clears its system alert. A ring
/// nobody answers goes away after [ringFor]; its event stays in History.
class RingCubit extends Cubit<RingState> {
  RingCubit({
    required HubSessions sessions,
    this.clearAlert,
    this.ringFor = const Duration(seconds: 30),
  }) : _sessions = sessions,
       super(const RingState());

  final HubSessions _sessions;

  /// Clears the ring's system notification (the push), when there is one.
  final Future<void> Function(String hubId, String eventId)? clearAlert;
  final Duration ringFor;

  HubRepository? _hub;
  StreamSubscription<HubUpdate>? _sub;
  Timer? _timer;
  int? _generation;

  /// Follows the active hub from now on.
  void start() {
    _sessions.addListener(_follow);
    _follow();
  }

  /// The active hub changed (another hub, demo mode): a ring from the old
  /// one can't be answered here any more.
  void _follow() {
    if (isClosed || _generation == _sessions.generation) return;
    _generation = _sessions.generation;
    unawaited(_sub?.cancel());
    _hub = _sessions.active;
    _sub = _hub?.updates.listen(_onUpdate);
    if (state.ring != null) _end();
  }

  void _onUpdate(HubUpdate u) {
    final hub = _hub;
    if (u is! RingArrived || hub == null || isClosed) return;
    final ring = DoorbellRing(
      hubId: hub.hubId,
      event: u.event,
      cameraName: u.cameraName,
      quiet: u.quiet,
    );
    _timer?.cancel();
    emit(
      RingState(ring: ring, answered: state.answered, effectId: state.effectId),
    );
    _timer = Timer(ringFor, _end);
    unawaited(_picture(hub, ring));
  }

  Future<void> _picture(HubRepository hub, DoorbellRing ring) async {
    final r = await hub.snapshot(ring.cameraId);
    final bytes = r.valueOrNull;
    if (isClosed || bytes == null || state.ring != ring) return;
    emit(
      RingState(
        ring: ring,
        picture: bytes,
        answered: state.answered,
        effectId: state.effectId,
      ),
    );
  }

  /// Answer: the camera opens, talking.
  void answer() {
    final ring = state.ring;
    if (ring == null) return;
    _timer?.cancel();
    unawaited(clearAlert?.call(ring.hubId, ring.event.id));
    emit(
      RingState(
        answered: ring,
        effect: RingEffect.answer,
        effectId: state.effectId + 1,
      ),
    );
  }

  /// The ring was answered from its system alert: the sheet goes too.
  void handled(String eventId) {
    if (state.ring?.event.id == eventId) _end();
  }

  /// Dismiss: the sheet and the alert go; the event stays.
  void dismiss() {
    final ring = state.ring;
    if (ring == null) return;
    unawaited(clearAlert?.call(ring.hubId, ring.event.id));
    _end();
  }

  void _end() {
    _timer?.cancel();
    if (isClosed) return;
    emit(RingState(answered: state.answered, effectId: state.effectId));
  }

  @override
  Future<void> close() async {
    _timer?.cancel();
    _sessions.removeListener(_follow);
    await _sub?.cancel();
    await super.close();
  }
}
