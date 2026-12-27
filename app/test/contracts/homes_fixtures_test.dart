import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:flutter_test/flutter_test.dart';

import 'hub_fixtures_test.dart' show normalize;

/// Read only by the hub and the cloud: which serials name no one camera.
const Set<String> hubAndCloudOnly = {'placeholder_serials.json'};

/// contracts/fixtures/homes: every cloud homes type round-trips its fixture
/// unchanged (contracts/homes.md). `camstead-domain` asserts the same
/// files from Rust; the `*_vector.json` files are crypto vectors
/// (test/features/homes/homes_crypto_test.dart).
final Map<String, Json Function(Json)> homesRoundTrips = {
  'link_ticket.json': (j) => LinkTicket.fromJson(j).toJson(),
  'link_request.json': (j) => LinkRequest.fromJson(j).toJson(),
  'link_update.json': (j) => LinkUpdate.fromJson(j).toJson(),
  'link_response.json': (j) => LinkResponse.fromJson(j).toJson(),
  'home_list.json': (j) => HomeList.fromJson(j).toJson(),
  // §1a, the other people of a home (ADR 0126).
  'home_list_member.json': (j) => HomeList.fromJson(j).toJson(),
  'member_ticket_request.json': (j) => MemberTicketRequest.fromJson(j).toJson(),
  'home_member_request.json': (j) => HomeMemberRequest.fromJson(j).toJson(),
  'home_member.json': (j) => HomeMember.fromJson(j).toJson(),
  'rejoin_token_request.json': (j) => RejoinTokenRequest.fromJson(j).toJson(),
  'rejoin_token.json': (j) => RejoinToken.fromJson(j).toJson(),
  'claim_request.json': (j) => ClaimRequest.fromJson(j).toJson(),
  'claim_result.json': (j) => ClaimResult.fromJson(j).toJson(),
  'claim_result_elsewhere.json': (j) => ClaimResult.fromJson(j).toJson(),
  'join_request_create.json': (j) => JoinRequestCreate.fromJson(j).toJson(),
  'join_requests.json': (j) => JoinRequests.fromJson(j).toJson(),
  // §2a, asking to join a whole home (ADR 0127).
  'join_request_create_home.json': (j) =>
      JoinRequestCreate.fromJson(j).toJson(),
  'join_requests_home.json': (j) => JoinRequests.fromJson(j).toJson(),
  'join_request_hub.json': (j) => HubJoinRequest.fromJson(j).toJson(),
  'join_invite_upload.json': (j) => JoinInviteUpload.fromJson(j).toJson(),
  'backup_upload.json': (j) => BackupUpload.fromJson(j).toJson(),
  'backup_list.json': (j) => BackupList.fromJson(j).toJson(),
  'backup.json': (j) => BackupMeta.fromJson(j).toJson(),
  'settings.json': (j) => SyncedSettings.fromJson(j).toJson(),
  'settings_put.json': (j) => SettingsPut.fromJson(j).toJson(),
  'history_upload.json': (j) => HistoryUpload.fromJson(j).toJson(),
  'history_uploaded.json': (j) => HistoryUploaded.fromJson(j).toJson(),
  'history_page.json': (j) => HistoryPage.fromJson(j).toJson(),
  // §8, Email me (ADR 0103).
  'hub_setup_email_sent.json': (j) => HubSetupEmailSent.fromJson(j).toJson(),
};

Json homesFixture(String name) => asJson(
  jsonDecode(File('../contracts/fixtures/homes/$name').readAsStringSync()),
);

void main() {
  final dir = Directory('../contracts/fixtures/homes');

  test('every homes fixture has a Dart model (or the app never reads it)', () {
    final files = dir
        .listSync()
        .whereType<File>()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && !n.endsWith('_vector.json'));
    expect(
      files.where(
        (f) => !homesRoundTrips.containsKey(f) && !hubAndCloudOnly.contains(f),
      ),
      isEmpty,
    );
  });

  for (final MapEntry(key: file, value: rt) in homesRoundTrips.entries) {
    test('$file round-trips', () {
      final json = homesFixture(file);
      expect(normalize(rt(json)), normalize(json), reason: file);
    });
  }

  test('join requests count what waits for an answer', () {
    final r = JoinRequests.fromJson(homesFixture('join_requests.json'));
    expect(r.pendingIncoming, 1);
    expect(r.outgoing.first.state, JoinState.approved);
    expect(r.outgoing.last.invite, isNull);
  });

  test('a request about a whole home carries the key to seal to', () {
    final r = JoinRequests.fromJson(homesFixture('join_requests_home.json'));
    expect(r.incoming.single.home, isTrue);
    expect(r.incoming.single.publicKey, isNotNull);
    expect(r.outgoing.map((o) => o.home), [true, false]);
    // Answered, it stays about the home.
    final answered = r.incoming.single.withState(JoinState.approved);
    expect(answered.home, isTrue);
    expect(answered.publicKey, r.incoming.single.publicKey);
  });

  test('a backup after the plan ended says until when', () {
    final list = BackupList.fromJson(homesFixture('backup_list.json'));
    expect(list.backups.first.restorableUntil, isNull);
    expect(list.backups.last.restorableUntil, DateTime.utc(2026, 11, 29, 3));
    expect(BackupMeta.fromJson(homesFixture('backup.json')).sealed, isNotNull);
  });

  test('unknown states from a newer cloud read safely', () {
    expect(ClaimOutcome.fromWire('future'), ClaimOutcome.unclaimed);
    expect(JoinState.fromWire('future'), JoinState.expired);
  });

  test('whose home it is, also from an older cloud', () {
    final member = homesFixture('home_list_member.json');
    expect(HomeList.fromJson(member).homes.single.owner, isFalse);
    final old = asJson((member['homes'] as List).single)..remove('owner');
    expect(Home.fromJson(old).owner, isTrue);
  });

  test('tokens and tickets never print', () {
    final ticket = LinkTicket.fromJson(homesFixture('link_ticket.json'));
    final token = RejoinToken.fromJson(homesFixture('rejoin_token.json'));
    expect(ticket.toString(), isNot(contains('eyJ')));
    expect(token.toString(), isNot(contains('eyJ')));
  });
}
