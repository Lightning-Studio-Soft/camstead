import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';

/// The signed-in account's homes in Camstead cloud (contracts/homes.md):
/// linked hubs and rejoin tokens, join requests, backups, settings sync and
/// alert history. Every call returns a [Result]; `plan_required` (403)
/// means the account's plan doesn't include it.
abstract interface class HomesRepository {
  /// A single-use ticket the hub links itself with (`PUT /v1/hub/account`).
  Future<Result<LinkTicket>> linkTicket();

  /// A single-use ticket that tells [hubId], and no other hub, whose phone
  /// this is (`PUT /v1/me/account`; ADR 0126).
  Future<Result<LinkTicket>> memberTicket(String hubId);

  /// The hubs linked to this account ([Home.owner]), then those it's a
  /// member of, each newest first.
  Future<Result<List<Home>>> homes();

  /// Unlinks a hub from the account side (a lost hub).
  Future<Result<void>> removeHome(String hubId);

  /// A short-lived token the hub accepts from its home network, bound to
  /// this phone's pairing key.
  Future<Result<RejoinToken>> rejoinToken(String hubId, String publicKey);

  /// Asks the owner of a claimed camera to join (the hub's `409 claimed`),
  /// or the owner of a whole home (§2a; `404` when nobody linked its hub).
  Future<Result<OutgoingJoinRequest>> askToJoin(JoinRequestCreate request);
  Future<Result<JoinRequests>> joinRequests();
  Future<Result<void>> denyJoin(String id);

  /// Approves a request to join a home: the invite the owner's hub made,
  /// sealed to the asker (§2a).
  Future<Result<void>> sendJoinInvite(String id, String sealed);

  /// Cancels (asker) or dismisses (owner) a request.
  Future<Result<void>> deleteJoin(String id);

  Future<Result<List<BackupMeta>>> backups();

  /// One backup with its sealed bytes.
  Future<Result<BackupMeta>> backup(String hubId);
  Future<Result<void>> deleteBackup(String hubId);

  Future<Result<SyncedSettings>> settings();

  /// `409 conflict` when another phone wrote first.
  Future<Result<SyncedSettings>> putSettings(SettingsPut put);

  /// Sync was turned off: the account's copy goes.
  Future<Result<void>> deleteSettings();

  /// A hub's sealed alert history (no account needed: the stream id is
  /// the capability), newest first.
  Future<Result<HistoryPage>> history(
    String stream, {
    String? before,
    int limit = 50,
  });
}
