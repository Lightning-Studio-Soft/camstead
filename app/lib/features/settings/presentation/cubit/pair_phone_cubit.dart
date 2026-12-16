import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class PairPhoneState extends Equatable {
  const PairPhoneState({
    this.loading = true,
    this.link,
    this.expiresAt,
    this.requests = const [],
    this.failed = false,
  });

  final bool loading;

  /// The hub's `camstead://pair` link, for the QR.
  final String? link;
  final DateTime? expiresAt;

  /// Who asks to join now (ADR 0107): approved in People.
  final List<PairRequestInfo> requests;
  final bool failed;

  @override
  List<Object?> get props => [loading, link, expiresAt, requests, failed];
}

/// Pair a phone (ADR 0109, the desktop hub): the QR of the hub inside the
/// app, like the hub console's. Once the hub has an owner, whoever scans
/// it asks to join, and the owner approves in People; the asks show here
/// as they come.
class PairPhoneCubit extends Cubit<PairPhoneState> {
  PairPhoneCubit({required this.phone, required this.hub, Clock? clock})
    : _clock = clock ?? const Clock(),
      super(const PairPhoneState()) {
    _updates = hub.updates.listen((u) {
      if (isClosed) return;
      switch (u) {
        case PairRequestArrived(:final request):
          _requests([
            for (final r in state.requests)
              if (r.id != request.id) r,
            request,
          ]);
        case PairRequestClosed(:final requestId):
          _requests([
            for (final r in state.requests)
              if (r.id != requestId) r,
          ]);
        default:
          break;
      }
    });
  }

  /// A pairing code lasts this long (`camstead-embed`'s `pair_link`).
  static const lasts = Duration(minutes: 10);

  final PhoneHub phone;
  final HubRepository hub;
  final Clock _clock;
  late final StreamSubscription<HubUpdate> _updates;

  void _requests(List<PairRequestInfo> requests) => emit(
    PairPhoneState(
      loading: state.loading,
      link: state.link,
      expiresAt: state.expiresAt,
      requests: requests,
      failed: state.failed,
    ),
  );

  /// A fresh code (also "New code").
  Future<void> load() async {
    hub.connect();
    try {
      final link = await phone.pairLink();
      final waiting = switch (await hub.pairRequests()) {
        Ok(:final value) => value,
        Err() => state.requests,
      };
      if (isClosed) return;
      emit(
        PairPhoneState(
          loading: false,
          link: link,
          expiresAt: _clock.now().add(lasts),
          requests: waiting,
        ),
      );
    } on Object catch (e) {
      Log.w('desktop-hub', 'no pairing link', e);
      if (!isClosed) {
        emit(
          PairPhoneState(
            loading: false,
            failed: true,
            requests: state.requests,
          ),
        );
      }
    }
  }

  @override
  Future<void> close() async {
    await _updates.cancel();
    await super.close();
  }
}
