import 'package:drift/drift.dart';

/// Hubs this phone paired with. The device token is in the secret store,
/// never here.
@DataClassName('PairedHubRow')
class PairedHubs extends Table {
  TextColumn get id => text()();
  TextColumn get name => text()();

  /// JSON list of home network `host:port` strings (pairing link, then
  /// what the hub reports).
  TextColumn get addresses => text()();
  TextColumn get fingerprint => text()();
  TextColumn get publicKey => text()();
  TextColumn get deviceId => text()();

  /// `owner` | `member`.
  TextColumn get role => text()();
  TextColumn get lastAddress => text().nullable()();

  /// JSON list of `host:port` on the owner's VPN (schema 2).
  TextColumn get vpnAddresses => text().withDefault(const Constant('[]'))();

  /// The helper the hub uses, learned from it (schema 2).
  TextColumn get helperUrl => text().nullable()();
  DateTimeColumn get pairedAt => dateTime()();

  @override
  Set<Column<Object>> get primaryKey => {id};
}

/// The last camera list per hub (contract JSON), shown at once on launch
/// while the hub answers, and when it doesn't.
@DataClassName('CachedCameraRow')
class CachedCameras extends Table {
  TextColumn get hubId => text()();
  TextColumn get id => text()();
  IntColumn get position => integer()();
  TextColumn get json => text()();
  DateTimeColumn get updatedAt => dateTime()();

  @override
  Set<Column<Object>> get primaryKey => {hubId, id};
}
