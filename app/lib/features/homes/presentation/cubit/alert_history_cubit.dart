import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// One alert from the cloud's history, opened on this phone.
class HistoryItem extends Equatable {
  const HistoryItem({
    required this.id,
    required this.at,
    required this.cameraName,
    required this.kind,
    this.ring = false,
  });

  /// From an entry's push v1 plaintext; null when it isn't an event.
  static HistoryItem? fromPlaintext(HistoryEntry entry, Json json) {
    if (json['kind'] != 'event') return null;
    try {
      final event = HubEvent.fromJson(asJson(json['event']));
      return HistoryItem(
        id: entry.id,
        at: event.startedAt,
        cameraName: json['cameraName'] as String? ?? '',
        kind: event.kind,
        ring: json['ring'] is Map,
      );
    } on Object {
      return null;
    }
  }

  final String id;
  final DateTime at;
  final String cameraName;

  /// A detection kind (`person`, `visitor`…).
  final String kind;

  /// A doorbell ring.
  final bool ring;

  @override
  List<Object?> get props => [id, at, cameraName, kind, ring];
}

/// Why history isn't being kept.
enum HistoryOff {
  /// The hub isn't linked to an account.
  notLinked,

  /// The owner's plan doesn't include it.
  needsPlus,
}

class AlertHistoryState extends Equatable {
  const AlertHistoryState({
    this.loading = true,
    this.items = const [],
    this.nextBefore,
    this.loadingMore = false,
    this.failure,
    this.off,
    this.days = 30,
  });

  final bool loading;

  /// Newest first.
  final List<HistoryItem> items;

  /// Where the next page starts; null at the end.
  final String? nextBefore;
  final bool loadingMore;
  final AppFailure? failure;

  /// Set when the hub isn't keeping new alerts in the cloud.
  final HistoryOff? off;

  /// How long alerts are kept.
  final int days;

  bool get hasMore => nextBefore != null;

  AlertHistoryState copyWith({
    bool? loading,
    List<HistoryItem>? items,
    String? Function()? nextBefore,
    bool? loadingMore,
    AppFailure? Function()? failure,
    HistoryOff? Function()? off,
    int? days,
  }) => AlertHistoryState(
    loading: loading ?? this.loading,
    items: items ?? this.items,
    nextBefore: nextBefore == null ? this.nextBefore : nextBefore(),
    loadingMore: loadingMore ?? this.loadingMore,
    failure: failure == null ? this.failure : failure(),
    off: off == null ? this.off : off(),
    days: days ?? this.days,
  );

  @override
  List<Object?> get props => [
    loading,
    items,
    nextBefore,
    loadingMore,
    failure,
    off,
    days,
  ];
}

/// Settings → Hub → Alert history (owners and admins; contracts/homes.md
/// §6): the hub's key opens the sealed alerts the cloud keeps, the last
/// day free and 30 days with Plus. The key is kept on the phone, so history still opens when the
/// hub is down.
class AlertHistoryCubit extends Cubit<AlertHistoryState> {
  AlertHistoryCubit({
    required HubRepository hub,
    required HomesRepository homes,
    required SecretStore secrets,
  }) : _hub = hub,
       _homes = homes,
       _secrets = secrets,
       super(const AlertHistoryState());

  final HubRepository _hub;
  final HomesRepository _homes;
  final SecretStore _secrets;
  HistoryKey? _key;
  String? _stream;

  static String cacheKey(String hubId) => 'homes.history.$hubId';

  Future<HistoryAccess?> _access() async {
    final r = await _hub.historyAccess();
    if (r case Ok(:final value)) {
      await _secrets.write(cacheKey(_hub.hubId), jsonEncode(value.toJson()));
      return value;
    }
    final cached = await _secrets.read(cacheKey(_hub.hubId));
    if (cached == null) return null;
    try {
      return HistoryAccess.fromJson(asJson(jsonDecode(cached)));
    } on Object {
      return null;
    }
  }

  Future<void> load() async {
    final access = await _access();
    if (isClosed) return;
    if (access == null) {
      emit(
        state.copyWith(
          loading: false,
          failure: () => const AppFailure(FailureKind.offline),
        ),
      );
      return;
    }
    _key = HistoryKey(hubId: _hub.hubId, key: access.key);
    _stream = access.stream;
    HistoryOff? off;
    if (!access.enabled) {
      // Owners can tell an unlinked hub from a plan without history.
      final link = _hub.role == HubRole.owner
          ? (await _hub.accountLink()).valueOrNull
          : null;
      off = link != null && !link.linked
          ? HistoryOff.notLinked
          : HistoryOff.needsPlus;
    }
    if (isClosed) return;
    final page = await _homes.history(access.stream);
    if (isClosed) return;
    switch (page) {
      case Err(:final failure):
        emit(
          state.copyWith(
            loading: false,
            failure: () => failure,
            off: () => off,
            days: access.days,
          ),
        );
      case Ok(:final value):
        emit(
          state.copyWith(
            loading: false,
            items: await _open(value.entries),
            nextBefore: () => value.nextBefore,
            failure: () => null,
            off: () => off,
            days: access.days,
          ),
        );
    }
  }

  /// The next page, at the end of the list.
  Future<void> more() async {
    final before = state.nextBefore;
    final stream = _stream;
    if (before == null || stream == null || state.loadingMore) return;
    emit(state.copyWith(loadingMore: true));
    final page = await _homes.history(stream, before: before);
    if (isClosed) return;
    switch (page) {
      case Err(:final failure):
        emit(state.copyWith(loadingMore: false, failure: () => failure));
      case Ok(:final value):
        emit(
          state.copyWith(
            loadingMore: false,
            items: [...state.items, ...await _open(value.entries)],
            nextBefore: () => value.nextBefore,
          ),
        );
    }
  }

  /// Entries that don't open (another hub's, tampered with) are left out.
  Future<List<HistoryItem>> _open(List<HistoryEntry> entries) async {
    final key = _key;
    if (key == null) return const [];
    final out = <HistoryItem>[];
    for (final e in entries) {
      final json = await key.open(e.id, e.sealed);
      final item = json == null ? null : HistoryItem.fromPlaintext(e, json);
      if (item != null) out.add(item);
    }
    return out;
  }
}
