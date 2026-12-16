import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/db/tables.dart';
import 'package:drift/drift.dart';

part 'hubs_dao.g.dart';

/// Paired hubs (core: `HubStore`).
@DriftAccessor(tables: [PairedHubs])
class HubsDao extends DatabaseAccessor<AppDatabase> with _$HubsDaoMixin {
  HubsDao(super.attachedDatabase);

  Future<List<PairedHubRow>> all() => (select(
    pairedHubs,
  )..orderBy([(h) => OrderingTerm(expression: h.pairedAt)])).get();

  Future<void> upsert(PairedHubsCompanion row) =>
      into(pairedHubs).insertOnConflictUpdate(row);

  Future<void> setLastAddress(String id, String address) =>
      (update(pairedHubs)..where((h) => h.id.equals(id))).write(
        PairedHubsCompanion(lastAddress: Value(address)),
      );

  Future<void> setReach(
    String id, {
    required String addresses,
    required String vpnAddresses,
    required String? helperUrl,
    required String role,
  }) => (update(pairedHubs)..where((h) => h.id.equals(id))).write(
    PairedHubsCompanion(
      addresses: Value(addresses),
      vpnAddresses: Value(vpnAddresses),
      helperUrl: Value(helperUrl),
      role: Value(role),
    ),
  );

  Future<void> rename(String id, String name) =>
      (update(pairedHubs)..where((h) => h.id.equals(id))).write(
        PairedHubsCompanion(name: Value(name)),
      );

  Future<void> remove(String id) =>
      (delete(pairedHubs)..where((h) => h.id.equals(id))).go();
}
