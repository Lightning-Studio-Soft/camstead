// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'hubs_dao.dart';

// ignore_for_file: type=lint
mixin _$HubsDaoMixin on DatabaseAccessor<AppDatabase> {
  $PairedHubsTable get pairedHubs => attachedDatabase.pairedHubs;
  HubsDaoManager get managers => HubsDaoManager(this);
}

class HubsDaoManager {
  final _$HubsDaoMixin _db;
  HubsDaoManager(this._db);
  $$PairedHubsTableTableManager get pairedHubs =>
      $$PairedHubsTableTableManager(_db.attachedDatabase, _db.pairedHubs);
}
