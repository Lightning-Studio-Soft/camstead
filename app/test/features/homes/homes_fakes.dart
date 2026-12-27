import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/homes/presentation/cubit/settings_sync_cubit.dart';

import '../../contracts/homes_fixtures_test.dart' show homesFixture;

/// The fixtures as the app reads them.
final List<Home> fixtureHomes = HomeList.fromJson(
  homesFixture('home_list.json'),
).homes;
final JoinRequests fixtureRequests = JoinRequests.fromJson(
  homesFixture('join_requests.json'),
);

/// Requests about a whole home (§2a).
final JoinRequests fixtureHomeRequests = JoinRequests.fromJson(
  homesFixture('join_requests_home.json'),
);
final List<BackupMeta> fixtureBackups = BackupList.fromJson(
  homesFixture('backup_list.json'),
).backups;
final BackupMeta fixtureBackup = BackupMeta.fromJson(
  homesFixture('backup.json'),
);

const planRequired = AppFailure(
  FailureKind.forbidden,
  code: 'plan_required',
  status: 403,
);

/// A [HomesRepository] with canned answers that records what was asked.
class FakeHomesRepository implements HomesRepository {
  Result<LinkTicket> ticket = Ok(
    LinkTicket.fromJson(homesFixture('link_ticket.json')),
  );
  Result<List<Home>> homeList = Ok(fixtureHomes);
  Result<RejoinToken> token = Ok(
    RejoinToken.fromJson(homesFixture('rejoin_token.json')),
  );
  Result<OutgoingJoinRequest> asked = Ok(fixtureRequests.outgoing.last);
  Result<JoinRequests> requests = Ok(fixtureRequests);
  Result<void> denied = const Ok(null);
  Result<List<BackupMeta>> backupList = Ok(fixtureBackups);
  Result<BackupMeta> backupOne = Ok(fixtureBackup);

  /// A `PUT /v1/me/settings` answers once this is done.
  Future<void>? putGate;
  Result<void> deleteAnswer = const Ok(null);
  Result<void> deleteSettingsAnswer = const Ok(null);
  Result<SyncedSettings> settingsDoc = const Ok(SyncedSettings());

  /// Answers to `PUT /v1/me/settings`, in order (then: accepted).
  final putAnswers = <Result<SyncedSettings>>[];
  Result<HistoryPage> Function(String stream, String? before) historyPage = (
    s,
    b,
  ) => const Ok(HistoryPage(entries: []));

  final calls = <String>[];
  final puts = <SettingsPut>[];
  JoinRequestCreate? lastAsk;

  @override
  Future<Result<LinkTicket>> linkTicket() async {
    calls.add('ticket');
    return ticket;
  }

  @override
  Future<Result<LinkTicket>> memberTicket(String hubId) async {
    calls.add('memberTicket $hubId');
    return ticket;
  }

  @override
  Future<Result<List<Home>>> homes() async {
    calls.add('homes');
    return homeList;
  }

  @override
  Future<Result<void>> removeHome(String hubId) async {
    calls.add('remove $hubId');
    return const Ok(null);
  }

  @override
  Future<Result<RejoinToken>> rejoinToken(
    String hubId,
    String publicKey,
  ) async {
    calls.add('rejoin $hubId $publicKey');
    return token;
  }

  @override
  Future<Result<OutgoingJoinRequest>> askToJoin(
    JoinRequestCreate request,
  ) async {
    calls.add('ask');
    lastAsk = request;
    return asked;
  }

  @override
  Future<Result<JoinRequests>> joinRequests() async {
    calls.add('requests');
    return requests;
  }

  @override
  Future<Result<void>> denyJoin(String id) async {
    calls.add('deny $id');
    return denied;
  }

  /// What went to an asker, sealed, by request id.
  final invites = <String, String>{};
  Result<void> inviteAnswer = const Ok(null);

  @override
  Future<Result<void>> sendJoinInvite(String id, String sealed) async {
    calls.add('invite $id');
    if (inviteAnswer.isOk) invites[id] = sealed;
    return inviteAnswer;
  }

  @override
  Future<Result<void>> deleteJoin(String id) async {
    calls.add('delete $id');
    return const Ok(null);
  }

  @override
  Future<Result<List<BackupMeta>>> backups() async {
    calls.add('backups');
    return backupList;
  }

  @override
  Future<Result<BackupMeta>> backup(String hubId) async {
    calls.add('backup $hubId');
    return backupOne;
  }

  @override
  Future<Result<void>> deleteBackup(String hubId) async {
    calls.add('deleteBackup $hubId');
    if (deleteAnswer case Ok()) {
      if (backupList case Ok(:final value)) {
        backupList = Ok([
          for (final b in value)
            if (b.hubId != hubId) b,
        ]);
      }
    }
    return deleteAnswer;
  }

  @override
  Future<Result<SyncedSettings>> settings() async {
    calls.add('settings');
    return settingsDoc;
  }

  @override
  Future<Result<SyncedSettings>> putSettings(SettingsPut put) async {
    calls.add('put ${put.revision}');
    puts.add(put);
    await putGate;
    if (putAnswers.isNotEmpty) return putAnswers.removeAt(0);
    return Ok(
      SyncedSettings(settings: put.settings, revision: put.revision + 1),
    );
  }

  @override
  Future<Result<void>> deleteSettings() async {
    calls.add('deleteSettings');
    return deleteSettingsAnswer;
  }

  @override
  Future<Result<HistoryPage>> history(
    String stream, {
    String? before,
    int limit = 50,
  }) async {
    calls.add('history $stream ${before ?? '-'}');
    return historyPage(stream, before);
  }
}

/// Recovery codes in memory.
RecoveryCodes memoryCodes([MemorySecretStore? secrets]) =>
    RecoveryCodes(secrets ?? MemorySecretStore());

/// The appearance, in memory.
class FakeAppearance implements SyncedAppearance {
  FakeAppearance([this.current = const Appearance()]);

  @override
  Appearance current;
  final _changes = StreamController<Appearance>.broadcast();
  final applied = <Appearance>[];

  @override
  Stream<Appearance> get changes => _changes.stream;

  @override
  Future<void> apply(Appearance appearance) async {
    applied.add(appearance);
    set(appearance);
  }

  /// The person changed it here.
  void set(Appearance a) {
    current = a;
    _changes.add(a);
  }
}
