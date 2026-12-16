// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'app_database.dart';

// ignore_for_file: type=lint
class $PairedHubsTable extends PairedHubs
    with TableInfo<$PairedHubsTable, PairedHubRow> {
  @override
  final GeneratedDatabase attachedDatabase;
  final String? _alias;
  $PairedHubsTable(this.attachedDatabase, [this._alias]);
  static const VerificationMeta _idMeta = const VerificationMeta('id');
  @override
  late final GeneratedColumn<String> id = GeneratedColumn<String>(
    'id',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _nameMeta = const VerificationMeta('name');
  @override
  late final GeneratedColumn<String> name = GeneratedColumn<String>(
    'name',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _addressesMeta = const VerificationMeta(
    'addresses',
  );
  @override
  late final GeneratedColumn<String> addresses = GeneratedColumn<String>(
    'addresses',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _fingerprintMeta = const VerificationMeta(
    'fingerprint',
  );
  @override
  late final GeneratedColumn<String> fingerprint = GeneratedColumn<String>(
    'fingerprint',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _publicKeyMeta = const VerificationMeta(
    'publicKey',
  );
  @override
  late final GeneratedColumn<String> publicKey = GeneratedColumn<String>(
    'public_key',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _deviceIdMeta = const VerificationMeta(
    'deviceId',
  );
  @override
  late final GeneratedColumn<String> deviceId = GeneratedColumn<String>(
    'device_id',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _roleMeta = const VerificationMeta('role');
  @override
  late final GeneratedColumn<String> role = GeneratedColumn<String>(
    'role',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _lastAddressMeta = const VerificationMeta(
    'lastAddress',
  );
  @override
  late final GeneratedColumn<String> lastAddress = GeneratedColumn<String>(
    'last_address',
    aliasedName,
    true,
    type: DriftSqlType.string,
    requiredDuringInsert: false,
  );
  static const VerificationMeta _vpnAddressesMeta = const VerificationMeta(
    'vpnAddresses',
  );
  @override
  late final GeneratedColumn<String> vpnAddresses = GeneratedColumn<String>(
    'vpn_addresses',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: false,
    defaultValue: const Constant('[]'),
  );
  static const VerificationMeta _helperUrlMeta = const VerificationMeta(
    'helperUrl',
  );
  @override
  late final GeneratedColumn<String> helperUrl = GeneratedColumn<String>(
    'helper_url',
    aliasedName,
    true,
    type: DriftSqlType.string,
    requiredDuringInsert: false,
  );
  static const VerificationMeta _pairedAtMeta = const VerificationMeta(
    'pairedAt',
  );
  @override
  late final GeneratedColumn<DateTime> pairedAt = GeneratedColumn<DateTime>(
    'paired_at',
    aliasedName,
    false,
    type: DriftSqlType.dateTime,
    requiredDuringInsert: true,
  );
  @override
  List<GeneratedColumn> get $columns => [
    id,
    name,
    addresses,
    fingerprint,
    publicKey,
    deviceId,
    role,
    lastAddress,
    vpnAddresses,
    helperUrl,
    pairedAt,
  ];
  @override
  String get aliasedName => _alias ?? actualTableName;
  @override
  String get actualTableName => $name;
  static const String $name = 'paired_hubs';
  @override
  VerificationContext validateIntegrity(
    Insertable<PairedHubRow> instance, {
    bool isInserting = false,
  }) {
    final context = VerificationContext();
    final data = instance.toColumns(true);
    if (data.containsKey('id')) {
      context.handle(_idMeta, id.isAcceptableOrUnknown(data['id']!, _idMeta));
    } else if (isInserting) {
      context.missing(_idMeta);
    }
    if (data.containsKey('name')) {
      context.handle(
        _nameMeta,
        name.isAcceptableOrUnknown(data['name']!, _nameMeta),
      );
    } else if (isInserting) {
      context.missing(_nameMeta);
    }
    if (data.containsKey('addresses')) {
      context.handle(
        _addressesMeta,
        addresses.isAcceptableOrUnknown(data['addresses']!, _addressesMeta),
      );
    } else if (isInserting) {
      context.missing(_addressesMeta);
    }
    if (data.containsKey('fingerprint')) {
      context.handle(
        _fingerprintMeta,
        fingerprint.isAcceptableOrUnknown(
          data['fingerprint']!,
          _fingerprintMeta,
        ),
      );
    } else if (isInserting) {
      context.missing(_fingerprintMeta);
    }
    if (data.containsKey('public_key')) {
      context.handle(
        _publicKeyMeta,
        publicKey.isAcceptableOrUnknown(data['public_key']!, _publicKeyMeta),
      );
    } else if (isInserting) {
      context.missing(_publicKeyMeta);
    }
    if (data.containsKey('device_id')) {
      context.handle(
        _deviceIdMeta,
        deviceId.isAcceptableOrUnknown(data['device_id']!, _deviceIdMeta),
      );
    } else if (isInserting) {
      context.missing(_deviceIdMeta);
    }
    if (data.containsKey('role')) {
      context.handle(
        _roleMeta,
        role.isAcceptableOrUnknown(data['role']!, _roleMeta),
      );
    } else if (isInserting) {
      context.missing(_roleMeta);
    }
    if (data.containsKey('last_address')) {
      context.handle(
        _lastAddressMeta,
        lastAddress.isAcceptableOrUnknown(
          data['last_address']!,
          _lastAddressMeta,
        ),
      );
    }
    if (data.containsKey('vpn_addresses')) {
      context.handle(
        _vpnAddressesMeta,
        vpnAddresses.isAcceptableOrUnknown(
          data['vpn_addresses']!,
          _vpnAddressesMeta,
        ),
      );
    }
    if (data.containsKey('helper_url')) {
      context.handle(
        _helperUrlMeta,
        helperUrl.isAcceptableOrUnknown(data['helper_url']!, _helperUrlMeta),
      );
    }
    if (data.containsKey('paired_at')) {
      context.handle(
        _pairedAtMeta,
        pairedAt.isAcceptableOrUnknown(data['paired_at']!, _pairedAtMeta),
      );
    } else if (isInserting) {
      context.missing(_pairedAtMeta);
    }
    return context;
  }

  @override
  Set<GeneratedColumn> get $primaryKey => {id};
  @override
  PairedHubRow map(Map<String, dynamic> data, {String? tablePrefix}) {
    final effectivePrefix = tablePrefix != null ? '$tablePrefix.' : '';
    return PairedHubRow(
      id: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}id'],
      )!,
      name: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}name'],
      )!,
      addresses: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}addresses'],
      )!,
      fingerprint: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}fingerprint'],
      )!,
      publicKey: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}public_key'],
      )!,
      deviceId: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}device_id'],
      )!,
      role: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}role'],
      )!,
      lastAddress: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}last_address'],
      ),
      vpnAddresses: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}vpn_addresses'],
      )!,
      helperUrl: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}helper_url'],
      ),
      pairedAt: attachedDatabase.typeMapping.read(
        DriftSqlType.dateTime,
        data['${effectivePrefix}paired_at'],
      )!,
    );
  }

  @override
  $PairedHubsTable createAlias(String alias) {
    return $PairedHubsTable(attachedDatabase, alias);
  }
}

class PairedHubRow extends DataClass implements Insertable<PairedHubRow> {
  final String id;
  final String name;

  /// JSON list of home network `host:port` strings (pairing link, then
  /// what the hub reports).
  final String addresses;
  final String fingerprint;
  final String publicKey;
  final String deviceId;

  /// `owner` | `member`.
  final String role;
  final String? lastAddress;

  /// JSON list of `host:port` on the owner's VPN (schema 2).
  final String vpnAddresses;

  /// The helper the hub uses, learned from it (schema 2).
  final String? helperUrl;
  final DateTime pairedAt;
  const PairedHubRow({
    required this.id,
    required this.name,
    required this.addresses,
    required this.fingerprint,
    required this.publicKey,
    required this.deviceId,
    required this.role,
    this.lastAddress,
    required this.vpnAddresses,
    this.helperUrl,
    required this.pairedAt,
  });
  @override
  Map<String, Expression> toColumns(bool nullToAbsent) {
    final map = <String, Expression>{};
    map['id'] = Variable<String>(id);
    map['name'] = Variable<String>(name);
    map['addresses'] = Variable<String>(addresses);
    map['fingerprint'] = Variable<String>(fingerprint);
    map['public_key'] = Variable<String>(publicKey);
    map['device_id'] = Variable<String>(deviceId);
    map['role'] = Variable<String>(role);
    if (!nullToAbsent || lastAddress != null) {
      map['last_address'] = Variable<String>(lastAddress);
    }
    map['vpn_addresses'] = Variable<String>(vpnAddresses);
    if (!nullToAbsent || helperUrl != null) {
      map['helper_url'] = Variable<String>(helperUrl);
    }
    map['paired_at'] = Variable<DateTime>(pairedAt);
    return map;
  }

  PairedHubsCompanion toCompanion(bool nullToAbsent) {
    return PairedHubsCompanion(
      id: Value(id),
      name: Value(name),
      addresses: Value(addresses),
      fingerprint: Value(fingerprint),
      publicKey: Value(publicKey),
      deviceId: Value(deviceId),
      role: Value(role),
      lastAddress: lastAddress == null && nullToAbsent
          ? const Value.absent()
          : Value(lastAddress),
      vpnAddresses: Value(vpnAddresses),
      helperUrl: helperUrl == null && nullToAbsent
          ? const Value.absent()
          : Value(helperUrl),
      pairedAt: Value(pairedAt),
    );
  }

  factory PairedHubRow.fromJson(
    Map<String, dynamic> json, {
    ValueSerializer? serializer,
  }) {
    serializer ??= driftRuntimeOptions.defaultSerializer;
    return PairedHubRow(
      id: serializer.fromJson<String>(json['id']),
      name: serializer.fromJson<String>(json['name']),
      addresses: serializer.fromJson<String>(json['addresses']),
      fingerprint: serializer.fromJson<String>(json['fingerprint']),
      publicKey: serializer.fromJson<String>(json['publicKey']),
      deviceId: serializer.fromJson<String>(json['deviceId']),
      role: serializer.fromJson<String>(json['role']),
      lastAddress: serializer.fromJson<String?>(json['lastAddress']),
      vpnAddresses: serializer.fromJson<String>(json['vpnAddresses']),
      helperUrl: serializer.fromJson<String?>(json['helperUrl']),
      pairedAt: serializer.fromJson<DateTime>(json['pairedAt']),
    );
  }
  @override
  Map<String, dynamic> toJson({ValueSerializer? serializer}) {
    serializer ??= driftRuntimeOptions.defaultSerializer;
    return <String, dynamic>{
      'id': serializer.toJson<String>(id),
      'name': serializer.toJson<String>(name),
      'addresses': serializer.toJson<String>(addresses),
      'fingerprint': serializer.toJson<String>(fingerprint),
      'publicKey': serializer.toJson<String>(publicKey),
      'deviceId': serializer.toJson<String>(deviceId),
      'role': serializer.toJson<String>(role),
      'lastAddress': serializer.toJson<String?>(lastAddress),
      'vpnAddresses': serializer.toJson<String>(vpnAddresses),
      'helperUrl': serializer.toJson<String?>(helperUrl),
      'pairedAt': serializer.toJson<DateTime>(pairedAt),
    };
  }

  PairedHubRow copyWith({
    String? id,
    String? name,
    String? addresses,
    String? fingerprint,
    String? publicKey,
    String? deviceId,
    String? role,
    Value<String?> lastAddress = const Value.absent(),
    String? vpnAddresses,
    Value<String?> helperUrl = const Value.absent(),
    DateTime? pairedAt,
  }) => PairedHubRow(
    id: id ?? this.id,
    name: name ?? this.name,
    addresses: addresses ?? this.addresses,
    fingerprint: fingerprint ?? this.fingerprint,
    publicKey: publicKey ?? this.publicKey,
    deviceId: deviceId ?? this.deviceId,
    role: role ?? this.role,
    lastAddress: lastAddress.present ? lastAddress.value : this.lastAddress,
    vpnAddresses: vpnAddresses ?? this.vpnAddresses,
    helperUrl: helperUrl.present ? helperUrl.value : this.helperUrl,
    pairedAt: pairedAt ?? this.pairedAt,
  );
  PairedHubRow copyWithCompanion(PairedHubsCompanion data) {
    return PairedHubRow(
      id: data.id.present ? data.id.value : this.id,
      name: data.name.present ? data.name.value : this.name,
      addresses: data.addresses.present ? data.addresses.value : this.addresses,
      fingerprint: data.fingerprint.present
          ? data.fingerprint.value
          : this.fingerprint,
      publicKey: data.publicKey.present ? data.publicKey.value : this.publicKey,
      deviceId: data.deviceId.present ? data.deviceId.value : this.deviceId,
      role: data.role.present ? data.role.value : this.role,
      lastAddress: data.lastAddress.present
          ? data.lastAddress.value
          : this.lastAddress,
      vpnAddresses: data.vpnAddresses.present
          ? data.vpnAddresses.value
          : this.vpnAddresses,
      helperUrl: data.helperUrl.present ? data.helperUrl.value : this.helperUrl,
      pairedAt: data.pairedAt.present ? data.pairedAt.value : this.pairedAt,
    );
  }

  @override
  String toString() {
    return (StringBuffer('PairedHubRow(')
          ..write('id: $id, ')
          ..write('name: $name, ')
          ..write('addresses: $addresses, ')
          ..write('fingerprint: $fingerprint, ')
          ..write('publicKey: $publicKey, ')
          ..write('deviceId: $deviceId, ')
          ..write('role: $role, ')
          ..write('lastAddress: $lastAddress, ')
          ..write('vpnAddresses: $vpnAddresses, ')
          ..write('helperUrl: $helperUrl, ')
          ..write('pairedAt: $pairedAt')
          ..write(')'))
        .toString();
  }

  @override
  int get hashCode => Object.hash(
    id,
    name,
    addresses,
    fingerprint,
    publicKey,
    deviceId,
    role,
    lastAddress,
    vpnAddresses,
    helperUrl,
    pairedAt,
  );
  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      (other is PairedHubRow &&
          other.id == this.id &&
          other.name == this.name &&
          other.addresses == this.addresses &&
          other.fingerprint == this.fingerprint &&
          other.publicKey == this.publicKey &&
          other.deviceId == this.deviceId &&
          other.role == this.role &&
          other.lastAddress == this.lastAddress &&
          other.vpnAddresses == this.vpnAddresses &&
          other.helperUrl == this.helperUrl &&
          other.pairedAt == this.pairedAt);
}

class PairedHubsCompanion extends UpdateCompanion<PairedHubRow> {
  final Value<String> id;
  final Value<String> name;
  final Value<String> addresses;
  final Value<String> fingerprint;
  final Value<String> publicKey;
  final Value<String> deviceId;
  final Value<String> role;
  final Value<String?> lastAddress;
  final Value<String> vpnAddresses;
  final Value<String?> helperUrl;
  final Value<DateTime> pairedAt;
  final Value<int> rowid;
  const PairedHubsCompanion({
    this.id = const Value.absent(),
    this.name = const Value.absent(),
    this.addresses = const Value.absent(),
    this.fingerprint = const Value.absent(),
    this.publicKey = const Value.absent(),
    this.deviceId = const Value.absent(),
    this.role = const Value.absent(),
    this.lastAddress = const Value.absent(),
    this.vpnAddresses = const Value.absent(),
    this.helperUrl = const Value.absent(),
    this.pairedAt = const Value.absent(),
    this.rowid = const Value.absent(),
  });
  PairedHubsCompanion.insert({
    required String id,
    required String name,
    required String addresses,
    required String fingerprint,
    required String publicKey,
    required String deviceId,
    required String role,
    this.lastAddress = const Value.absent(),
    this.vpnAddresses = const Value.absent(),
    this.helperUrl = const Value.absent(),
    required DateTime pairedAt,
    this.rowid = const Value.absent(),
  }) : id = Value(id),
       name = Value(name),
       addresses = Value(addresses),
       fingerprint = Value(fingerprint),
       publicKey = Value(publicKey),
       deviceId = Value(deviceId),
       role = Value(role),
       pairedAt = Value(pairedAt);
  static Insertable<PairedHubRow> custom({
    Expression<String>? id,
    Expression<String>? name,
    Expression<String>? addresses,
    Expression<String>? fingerprint,
    Expression<String>? publicKey,
    Expression<String>? deviceId,
    Expression<String>? role,
    Expression<String>? lastAddress,
    Expression<String>? vpnAddresses,
    Expression<String>? helperUrl,
    Expression<DateTime>? pairedAt,
    Expression<int>? rowid,
  }) {
    return RawValuesInsertable({
      if (id != null) 'id': id,
      if (name != null) 'name': name,
      if (addresses != null) 'addresses': addresses,
      if (fingerprint != null) 'fingerprint': fingerprint,
      if (publicKey != null) 'public_key': publicKey,
      if (deviceId != null) 'device_id': deviceId,
      if (role != null) 'role': role,
      if (lastAddress != null) 'last_address': lastAddress,
      if (vpnAddresses != null) 'vpn_addresses': vpnAddresses,
      if (helperUrl != null) 'helper_url': helperUrl,
      if (pairedAt != null) 'paired_at': pairedAt,
      if (rowid != null) 'rowid': rowid,
    });
  }

  PairedHubsCompanion copyWith({
    Value<String>? id,
    Value<String>? name,
    Value<String>? addresses,
    Value<String>? fingerprint,
    Value<String>? publicKey,
    Value<String>? deviceId,
    Value<String>? role,
    Value<String?>? lastAddress,
    Value<String>? vpnAddresses,
    Value<String?>? helperUrl,
    Value<DateTime>? pairedAt,
    Value<int>? rowid,
  }) {
    return PairedHubsCompanion(
      id: id ?? this.id,
      name: name ?? this.name,
      addresses: addresses ?? this.addresses,
      fingerprint: fingerprint ?? this.fingerprint,
      publicKey: publicKey ?? this.publicKey,
      deviceId: deviceId ?? this.deviceId,
      role: role ?? this.role,
      lastAddress: lastAddress ?? this.lastAddress,
      vpnAddresses: vpnAddresses ?? this.vpnAddresses,
      helperUrl: helperUrl ?? this.helperUrl,
      pairedAt: pairedAt ?? this.pairedAt,
      rowid: rowid ?? this.rowid,
    );
  }

  @override
  Map<String, Expression> toColumns(bool nullToAbsent) {
    final map = <String, Expression>{};
    if (id.present) {
      map['id'] = Variable<String>(id.value);
    }
    if (name.present) {
      map['name'] = Variable<String>(name.value);
    }
    if (addresses.present) {
      map['addresses'] = Variable<String>(addresses.value);
    }
    if (fingerprint.present) {
      map['fingerprint'] = Variable<String>(fingerprint.value);
    }
    if (publicKey.present) {
      map['public_key'] = Variable<String>(publicKey.value);
    }
    if (deviceId.present) {
      map['device_id'] = Variable<String>(deviceId.value);
    }
    if (role.present) {
      map['role'] = Variable<String>(role.value);
    }
    if (lastAddress.present) {
      map['last_address'] = Variable<String>(lastAddress.value);
    }
    if (vpnAddresses.present) {
      map['vpn_addresses'] = Variable<String>(vpnAddresses.value);
    }
    if (helperUrl.present) {
      map['helper_url'] = Variable<String>(helperUrl.value);
    }
    if (pairedAt.present) {
      map['paired_at'] = Variable<DateTime>(pairedAt.value);
    }
    if (rowid.present) {
      map['rowid'] = Variable<int>(rowid.value);
    }
    return map;
  }

  @override
  String toString() {
    return (StringBuffer('PairedHubsCompanion(')
          ..write('id: $id, ')
          ..write('name: $name, ')
          ..write('addresses: $addresses, ')
          ..write('fingerprint: $fingerprint, ')
          ..write('publicKey: $publicKey, ')
          ..write('deviceId: $deviceId, ')
          ..write('role: $role, ')
          ..write('lastAddress: $lastAddress, ')
          ..write('vpnAddresses: $vpnAddresses, ')
          ..write('helperUrl: $helperUrl, ')
          ..write('pairedAt: $pairedAt, ')
          ..write('rowid: $rowid')
          ..write(')'))
        .toString();
  }
}

class $CachedCamerasTable extends CachedCameras
    with TableInfo<$CachedCamerasTable, CachedCameraRow> {
  @override
  final GeneratedDatabase attachedDatabase;
  final String? _alias;
  $CachedCamerasTable(this.attachedDatabase, [this._alias]);
  static const VerificationMeta _hubIdMeta = const VerificationMeta('hubId');
  @override
  late final GeneratedColumn<String> hubId = GeneratedColumn<String>(
    'hub_id',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _idMeta = const VerificationMeta('id');
  @override
  late final GeneratedColumn<String> id = GeneratedColumn<String>(
    'id',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _positionMeta = const VerificationMeta(
    'position',
  );
  @override
  late final GeneratedColumn<int> position = GeneratedColumn<int>(
    'position',
    aliasedName,
    false,
    type: DriftSqlType.int,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _jsonMeta = const VerificationMeta('json');
  @override
  late final GeneratedColumn<String> json = GeneratedColumn<String>(
    'json',
    aliasedName,
    false,
    type: DriftSqlType.string,
    requiredDuringInsert: true,
  );
  static const VerificationMeta _updatedAtMeta = const VerificationMeta(
    'updatedAt',
  );
  @override
  late final GeneratedColumn<DateTime> updatedAt = GeneratedColumn<DateTime>(
    'updated_at',
    aliasedName,
    false,
    type: DriftSqlType.dateTime,
    requiredDuringInsert: true,
  );
  @override
  List<GeneratedColumn> get $columns => [hubId, id, position, json, updatedAt];
  @override
  String get aliasedName => _alias ?? actualTableName;
  @override
  String get actualTableName => $name;
  static const String $name = 'cached_cameras';
  @override
  VerificationContext validateIntegrity(
    Insertable<CachedCameraRow> instance, {
    bool isInserting = false,
  }) {
    final context = VerificationContext();
    final data = instance.toColumns(true);
    if (data.containsKey('hub_id')) {
      context.handle(
        _hubIdMeta,
        hubId.isAcceptableOrUnknown(data['hub_id']!, _hubIdMeta),
      );
    } else if (isInserting) {
      context.missing(_hubIdMeta);
    }
    if (data.containsKey('id')) {
      context.handle(_idMeta, id.isAcceptableOrUnknown(data['id']!, _idMeta));
    } else if (isInserting) {
      context.missing(_idMeta);
    }
    if (data.containsKey('position')) {
      context.handle(
        _positionMeta,
        position.isAcceptableOrUnknown(data['position']!, _positionMeta),
      );
    } else if (isInserting) {
      context.missing(_positionMeta);
    }
    if (data.containsKey('json')) {
      context.handle(
        _jsonMeta,
        json.isAcceptableOrUnknown(data['json']!, _jsonMeta),
      );
    } else if (isInserting) {
      context.missing(_jsonMeta);
    }
    if (data.containsKey('updated_at')) {
      context.handle(
        _updatedAtMeta,
        updatedAt.isAcceptableOrUnknown(data['updated_at']!, _updatedAtMeta),
      );
    } else if (isInserting) {
      context.missing(_updatedAtMeta);
    }
    return context;
  }

  @override
  Set<GeneratedColumn> get $primaryKey => {hubId, id};
  @override
  CachedCameraRow map(Map<String, dynamic> data, {String? tablePrefix}) {
    final effectivePrefix = tablePrefix != null ? '$tablePrefix.' : '';
    return CachedCameraRow(
      hubId: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}hub_id'],
      )!,
      id: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}id'],
      )!,
      position: attachedDatabase.typeMapping.read(
        DriftSqlType.int,
        data['${effectivePrefix}position'],
      )!,
      json: attachedDatabase.typeMapping.read(
        DriftSqlType.string,
        data['${effectivePrefix}json'],
      )!,
      updatedAt: attachedDatabase.typeMapping.read(
        DriftSqlType.dateTime,
        data['${effectivePrefix}updated_at'],
      )!,
    );
  }

  @override
  $CachedCamerasTable createAlias(String alias) {
    return $CachedCamerasTable(attachedDatabase, alias);
  }
}

class CachedCameraRow extends DataClass implements Insertable<CachedCameraRow> {
  final String hubId;
  final String id;
  final int position;
  final String json;
  final DateTime updatedAt;
  const CachedCameraRow({
    required this.hubId,
    required this.id,
    required this.position,
    required this.json,
    required this.updatedAt,
  });
  @override
  Map<String, Expression> toColumns(bool nullToAbsent) {
    final map = <String, Expression>{};
    map['hub_id'] = Variable<String>(hubId);
    map['id'] = Variable<String>(id);
    map['position'] = Variable<int>(position);
    map['json'] = Variable<String>(json);
    map['updated_at'] = Variable<DateTime>(updatedAt);
    return map;
  }

  CachedCamerasCompanion toCompanion(bool nullToAbsent) {
    return CachedCamerasCompanion(
      hubId: Value(hubId),
      id: Value(id),
      position: Value(position),
      json: Value(json),
      updatedAt: Value(updatedAt),
    );
  }

  factory CachedCameraRow.fromJson(
    Map<String, dynamic> json, {
    ValueSerializer? serializer,
  }) {
    serializer ??= driftRuntimeOptions.defaultSerializer;
    return CachedCameraRow(
      hubId: serializer.fromJson<String>(json['hubId']),
      id: serializer.fromJson<String>(json['id']),
      position: serializer.fromJson<int>(json['position']),
      json: serializer.fromJson<String>(json['json']),
      updatedAt: serializer.fromJson<DateTime>(json['updatedAt']),
    );
  }
  @override
  Map<String, dynamic> toJson({ValueSerializer? serializer}) {
    serializer ??= driftRuntimeOptions.defaultSerializer;
    return <String, dynamic>{
      'hubId': serializer.toJson<String>(hubId),
      'id': serializer.toJson<String>(id),
      'position': serializer.toJson<int>(position),
      'json': serializer.toJson<String>(json),
      'updatedAt': serializer.toJson<DateTime>(updatedAt),
    };
  }

  CachedCameraRow copyWith({
    String? hubId,
    String? id,
    int? position,
    String? json,
    DateTime? updatedAt,
  }) => CachedCameraRow(
    hubId: hubId ?? this.hubId,
    id: id ?? this.id,
    position: position ?? this.position,
    json: json ?? this.json,
    updatedAt: updatedAt ?? this.updatedAt,
  );
  CachedCameraRow copyWithCompanion(CachedCamerasCompanion data) {
    return CachedCameraRow(
      hubId: data.hubId.present ? data.hubId.value : this.hubId,
      id: data.id.present ? data.id.value : this.id,
      position: data.position.present ? data.position.value : this.position,
      json: data.json.present ? data.json.value : this.json,
      updatedAt: data.updatedAt.present ? data.updatedAt.value : this.updatedAt,
    );
  }

  @override
  String toString() {
    return (StringBuffer('CachedCameraRow(')
          ..write('hubId: $hubId, ')
          ..write('id: $id, ')
          ..write('position: $position, ')
          ..write('json: $json, ')
          ..write('updatedAt: $updatedAt')
          ..write(')'))
        .toString();
  }

  @override
  int get hashCode => Object.hash(hubId, id, position, json, updatedAt);
  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      (other is CachedCameraRow &&
          other.hubId == this.hubId &&
          other.id == this.id &&
          other.position == this.position &&
          other.json == this.json &&
          other.updatedAt == this.updatedAt);
}

class CachedCamerasCompanion extends UpdateCompanion<CachedCameraRow> {
  final Value<String> hubId;
  final Value<String> id;
  final Value<int> position;
  final Value<String> json;
  final Value<DateTime> updatedAt;
  final Value<int> rowid;
  const CachedCamerasCompanion({
    this.hubId = const Value.absent(),
    this.id = const Value.absent(),
    this.position = const Value.absent(),
    this.json = const Value.absent(),
    this.updatedAt = const Value.absent(),
    this.rowid = const Value.absent(),
  });
  CachedCamerasCompanion.insert({
    required String hubId,
    required String id,
    required int position,
    required String json,
    required DateTime updatedAt,
    this.rowid = const Value.absent(),
  }) : hubId = Value(hubId),
       id = Value(id),
       position = Value(position),
       json = Value(json),
       updatedAt = Value(updatedAt);
  static Insertable<CachedCameraRow> custom({
    Expression<String>? hubId,
    Expression<String>? id,
    Expression<int>? position,
    Expression<String>? json,
    Expression<DateTime>? updatedAt,
    Expression<int>? rowid,
  }) {
    return RawValuesInsertable({
      if (hubId != null) 'hub_id': hubId,
      if (id != null) 'id': id,
      if (position != null) 'position': position,
      if (json != null) 'json': json,
      if (updatedAt != null) 'updated_at': updatedAt,
      if (rowid != null) 'rowid': rowid,
    });
  }

  CachedCamerasCompanion copyWith({
    Value<String>? hubId,
    Value<String>? id,
    Value<int>? position,
    Value<String>? json,
    Value<DateTime>? updatedAt,
    Value<int>? rowid,
  }) {
    return CachedCamerasCompanion(
      hubId: hubId ?? this.hubId,
      id: id ?? this.id,
      position: position ?? this.position,
      json: json ?? this.json,
      updatedAt: updatedAt ?? this.updatedAt,
      rowid: rowid ?? this.rowid,
    );
  }

  @override
  Map<String, Expression> toColumns(bool nullToAbsent) {
    final map = <String, Expression>{};
    if (hubId.present) {
      map['hub_id'] = Variable<String>(hubId.value);
    }
    if (id.present) {
      map['id'] = Variable<String>(id.value);
    }
    if (position.present) {
      map['position'] = Variable<int>(position.value);
    }
    if (json.present) {
      map['json'] = Variable<String>(json.value);
    }
    if (updatedAt.present) {
      map['updated_at'] = Variable<DateTime>(updatedAt.value);
    }
    if (rowid.present) {
      map['rowid'] = Variable<int>(rowid.value);
    }
    return map;
  }

  @override
  String toString() {
    return (StringBuffer('CachedCamerasCompanion(')
          ..write('hubId: $hubId, ')
          ..write('id: $id, ')
          ..write('position: $position, ')
          ..write('json: $json, ')
          ..write('updatedAt: $updatedAt, ')
          ..write('rowid: $rowid')
          ..write(')'))
        .toString();
  }
}

abstract class _$AppDatabase extends GeneratedDatabase {
  _$AppDatabase(QueryExecutor e) : super(e);
  $AppDatabaseManager get managers => $AppDatabaseManager(this);
  late final $PairedHubsTable pairedHubs = $PairedHubsTable(this);
  late final $CachedCamerasTable cachedCameras = $CachedCamerasTable(this);
  late final HubsDao hubsDao = HubsDao(this as AppDatabase);
  late final CameraCacheDao cameraCacheDao = CameraCacheDao(
    this as AppDatabase,
  );
  @override
  Iterable<TableInfo<Table, Object?>> get allTables =>
      allSchemaEntities.whereType<TableInfo<Table, Object?>>();
  @override
  List<DatabaseSchemaEntity> get allSchemaEntities => [
    pairedHubs,
    cachedCameras,
  ];
  @override
  DriftDatabaseOptions get options =>
      const DriftDatabaseOptions(storeDateTimeAsText: true);
}

typedef $$PairedHubsTableCreateCompanionBuilder = PairedHubsCompanion Function({
  required String id,
  required String name,
  required String addresses,
  required String fingerprint,
  required String publicKey,
  required String deviceId,
  required String role,
  Value<String?> lastAddress,
  Value<String> vpnAddresses,
  Value<String?> helperUrl,
  required DateTime pairedAt,
  Value<int> rowid,
});
typedef $$PairedHubsTableUpdateCompanionBuilder = PairedHubsCompanion Function({
  Value<String> id,
  Value<String> name,
  Value<String> addresses,
  Value<String> fingerprint,
  Value<String> publicKey,
  Value<String> deviceId,
  Value<String> role,
  Value<String?> lastAddress,
  Value<String> vpnAddresses,
  Value<String?> helperUrl,
  Value<DateTime> pairedAt,
  Value<int> rowid,
});

class $$PairedHubsTableFilterComposer
    extends Composer<_$AppDatabase, $PairedHubsTable> {
  $$PairedHubsTableFilterComposer({
    required super.$db,
    required super.$table,
    super.joinBuilder,
    super.$addJoinBuilderToRootComposer,
    super.$removeJoinBuilderFromRootComposer,
  });
  ColumnFilters<String> get id => $composableBuilder(
    column: $table.id,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get name => $composableBuilder(
    column: $table.name,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get addresses => $composableBuilder(
    column: $table.addresses,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get fingerprint => $composableBuilder(
    column: $table.fingerprint,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get publicKey => $composableBuilder(
    column: $table.publicKey,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get deviceId => $composableBuilder(
    column: $table.deviceId,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get role => $composableBuilder(
    column: $table.role,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get lastAddress => $composableBuilder(
    column: $table.lastAddress,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get vpnAddresses => $composableBuilder(
    column: $table.vpnAddresses,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get helperUrl => $composableBuilder(
    column: $table.helperUrl,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<DateTime> get pairedAt => $composableBuilder(
    column: $table.pairedAt,
    builder: (column) => ColumnFilters(column),
  );
}

class $$PairedHubsTableOrderingComposer
    extends Composer<_$AppDatabase, $PairedHubsTable> {
  $$PairedHubsTableOrderingComposer({
    required super.$db,
    required super.$table,
    super.joinBuilder,
    super.$addJoinBuilderToRootComposer,
    super.$removeJoinBuilderFromRootComposer,
  });
  ColumnOrderings<String> get id => $composableBuilder(
    column: $table.id,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get name => $composableBuilder(
    column: $table.name,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get addresses => $composableBuilder(
    column: $table.addresses,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get fingerprint => $composableBuilder(
    column: $table.fingerprint,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get publicKey => $composableBuilder(
    column: $table.publicKey,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get deviceId => $composableBuilder(
    column: $table.deviceId,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get role => $composableBuilder(
    column: $table.role,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get lastAddress => $composableBuilder(
    column: $table.lastAddress,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get vpnAddresses => $composableBuilder(
    column: $table.vpnAddresses,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get helperUrl => $composableBuilder(
    column: $table.helperUrl,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<DateTime> get pairedAt => $composableBuilder(
    column: $table.pairedAt,
    builder: (column) => ColumnOrderings(column),
  );
}

class $$PairedHubsTableAnnotationComposer
    extends Composer<_$AppDatabase, $PairedHubsTable> {
  $$PairedHubsTableAnnotationComposer({
    required super.$db,
    required super.$table,
    super.joinBuilder,
    super.$addJoinBuilderToRootComposer,
    super.$removeJoinBuilderFromRootComposer,
  });
  GeneratedColumn<String> get id =>
      $composableBuilder(column: $table.id, builder: (column) => column);

  GeneratedColumn<String> get name =>
      $composableBuilder(column: $table.name, builder: (column) => column);

  GeneratedColumn<String> get addresses =>
      $composableBuilder(column: $table.addresses, builder: (column) => column);

  GeneratedColumn<String> get fingerprint => $composableBuilder(
    column: $table.fingerprint,
    builder: (column) => column,
  );

  GeneratedColumn<String> get publicKey =>
      $composableBuilder(column: $table.publicKey, builder: (column) => column);

  GeneratedColumn<String> get deviceId =>
      $composableBuilder(column: $table.deviceId, builder: (column) => column);

  GeneratedColumn<String> get role =>
      $composableBuilder(column: $table.role, builder: (column) => column);

  GeneratedColumn<String> get lastAddress => $composableBuilder(
    column: $table.lastAddress,
    builder: (column) => column,
  );

  GeneratedColumn<String> get vpnAddresses => $composableBuilder(
    column: $table.vpnAddresses,
    builder: (column) => column,
  );

  GeneratedColumn<String> get helperUrl =>
      $composableBuilder(column: $table.helperUrl, builder: (column) => column);

  GeneratedColumn<DateTime> get pairedAt =>
      $composableBuilder(column: $table.pairedAt, builder: (column) => column);
}

class $$PairedHubsTableTableManager
    extends
        RootTableManager<
          _$AppDatabase,
          $PairedHubsTable,
          PairedHubRow,
          $$PairedHubsTableFilterComposer,
          $$PairedHubsTableOrderingComposer,
          $$PairedHubsTableAnnotationComposer,
          $$PairedHubsTableCreateCompanionBuilder,
          $$PairedHubsTableUpdateCompanionBuilder,
          (
            PairedHubRow,
            BaseReferences<_$AppDatabase, $PairedHubsTable, PairedHubRow>,
          ),
          PairedHubRow,
          PrefetchHooks Function()
        > {
  $$PairedHubsTableTableManager(_$AppDatabase db, $PairedHubsTable table)
    : super(
        TableManagerState(
          db: db,
          table: table,
          createFilteringComposer: () =>
              $$PairedHubsTableFilterComposer($db: db, $table: table),
          createOrderingComposer: () =>
              $$PairedHubsTableOrderingComposer($db: db, $table: table),
          createComputedFieldComposer: () =>
              $$PairedHubsTableAnnotationComposer($db: db, $table: table),
          updateCompanionCallback:
              ({
                Value<String> id = const Value.absent(),
                Value<String> name = const Value.absent(),
                Value<String> addresses = const Value.absent(),
                Value<String> fingerprint = const Value.absent(),
                Value<String> publicKey = const Value.absent(),
                Value<String> deviceId = const Value.absent(),
                Value<String> role = const Value.absent(),
                Value<String?> lastAddress = const Value.absent(),
                Value<String> vpnAddresses = const Value.absent(),
                Value<String?> helperUrl = const Value.absent(),
                Value<DateTime> pairedAt = const Value.absent(),
                Value<int> rowid = const Value.absent(),
              }) => PairedHubsCompanion(
                id: id,
                name: name,
                addresses: addresses,
                fingerprint: fingerprint,
                publicKey: publicKey,
                deviceId: deviceId,
                role: role,
                lastAddress: lastAddress,
                vpnAddresses: vpnAddresses,
                helperUrl: helperUrl,
                pairedAt: pairedAt,
                rowid: rowid,
              ),
          createCompanionCallback:
              ({
                required String id,
                required String name,
                required String addresses,
                required String fingerprint,
                required String publicKey,
                required String deviceId,
                required String role,
                Value<String?> lastAddress = const Value.absent(),
                Value<String> vpnAddresses = const Value.absent(),
                Value<String?> helperUrl = const Value.absent(),
                required DateTime pairedAt,
                Value<int> rowid = const Value.absent(),
              }) => PairedHubsCompanion.insert(
                id: id,
                name: name,
                addresses: addresses,
                fingerprint: fingerprint,
                publicKey: publicKey,
                deviceId: deviceId,
                role: role,
                lastAddress: lastAddress,
                vpnAddresses: vpnAddresses,
                helperUrl: helperUrl,
                pairedAt: pairedAt,
                rowid: rowid,
              ),
          withReferenceMapper: (p0) => p0
              .map(
                (e) => (
                  e.readTable<$PairedHubsTable, PairedHubRow>(table),
                  BaseReferences<_$AppDatabase, $PairedHubsTable, PairedHubRow>(
                    db,
                    table,
                    e,
                  ),
                ),
              )
              .toList(),
          prefetchHooksCallback: null,
        ),
      );
}

typedef $$PairedHubsTableProcessedTableManager =
    ProcessedTableManager<
      _$AppDatabase,
      $PairedHubsTable,
      PairedHubRow,
      $$PairedHubsTableFilterComposer,
      $$PairedHubsTableOrderingComposer,
      $$PairedHubsTableAnnotationComposer,
      $$PairedHubsTableCreateCompanionBuilder,
      $$PairedHubsTableUpdateCompanionBuilder,
      (
        PairedHubRow,
        BaseReferences<_$AppDatabase, $PairedHubsTable, PairedHubRow>,
      ),
      PairedHubRow,
      PrefetchHooks Function()
    >;
typedef $$CachedCamerasTableCreateCompanionBuilder =
    CachedCamerasCompanion Function({
      required String hubId,
      required String id,
      required int position,
      required String json,
      required DateTime updatedAt,
      Value<int> rowid,
    });
typedef $$CachedCamerasTableUpdateCompanionBuilder =
    CachedCamerasCompanion Function({
      Value<String> hubId,
      Value<String> id,
      Value<int> position,
      Value<String> json,
      Value<DateTime> updatedAt,
      Value<int> rowid,
    });

class $$CachedCamerasTableFilterComposer
    extends Composer<_$AppDatabase, $CachedCamerasTable> {
  $$CachedCamerasTableFilterComposer({
    required super.$db,
    required super.$table,
    super.joinBuilder,
    super.$addJoinBuilderToRootComposer,
    super.$removeJoinBuilderFromRootComposer,
  });
  ColumnFilters<String> get hubId => $composableBuilder(
    column: $table.hubId,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get id => $composableBuilder(
    column: $table.id,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<int> get position => $composableBuilder(
    column: $table.position,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<String> get json => $composableBuilder(
    column: $table.json,
    builder: (column) => ColumnFilters(column),
  );

  ColumnFilters<DateTime> get updatedAt => $composableBuilder(
    column: $table.updatedAt,
    builder: (column) => ColumnFilters(column),
  );
}

class $$CachedCamerasTableOrderingComposer
    extends Composer<_$AppDatabase, $CachedCamerasTable> {
  $$CachedCamerasTableOrderingComposer({
    required super.$db,
    required super.$table,
    super.joinBuilder,
    super.$addJoinBuilderToRootComposer,
    super.$removeJoinBuilderFromRootComposer,
  });
  ColumnOrderings<String> get hubId => $composableBuilder(
    column: $table.hubId,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get id => $composableBuilder(
    column: $table.id,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<int> get position => $composableBuilder(
    column: $table.position,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<String> get json => $composableBuilder(
    column: $table.json,
    builder: (column) => ColumnOrderings(column),
  );

  ColumnOrderings<DateTime> get updatedAt => $composableBuilder(
    column: $table.updatedAt,
    builder: (column) => ColumnOrderings(column),
  );
}

class $$CachedCamerasTableAnnotationComposer
    extends Composer<_$AppDatabase, $CachedCamerasTable> {
  $$CachedCamerasTableAnnotationComposer({
    required super.$db,
    required super.$table,
    super.joinBuilder,
    super.$addJoinBuilderToRootComposer,
    super.$removeJoinBuilderFromRootComposer,
  });
  GeneratedColumn<String> get hubId =>
      $composableBuilder(column: $table.hubId, builder: (column) => column);

  GeneratedColumn<String> get id =>
      $composableBuilder(column: $table.id, builder: (column) => column);

  GeneratedColumn<int> get position =>
      $composableBuilder(column: $table.position, builder: (column) => column);

  GeneratedColumn<String> get json =>
      $composableBuilder(column: $table.json, builder: (column) => column);

  GeneratedColumn<DateTime> get updatedAt =>
      $composableBuilder(column: $table.updatedAt, builder: (column) => column);
}

class $$CachedCamerasTableTableManager
    extends
        RootTableManager<
          _$AppDatabase,
          $CachedCamerasTable,
          CachedCameraRow,
          $$CachedCamerasTableFilterComposer,
          $$CachedCamerasTableOrderingComposer,
          $$CachedCamerasTableAnnotationComposer,
          $$CachedCamerasTableCreateCompanionBuilder,
          $$CachedCamerasTableUpdateCompanionBuilder,
          (
            CachedCameraRow,
            BaseReferences<_$AppDatabase, $CachedCamerasTable, CachedCameraRow>,
          ),
          CachedCameraRow,
          PrefetchHooks Function()
        > {
  $$CachedCamerasTableTableManager(_$AppDatabase db, $CachedCamerasTable table)
    : super(
        TableManagerState(
          db: db,
          table: table,
          createFilteringComposer: () =>
              $$CachedCamerasTableFilterComposer($db: db, $table: table),
          createOrderingComposer: () =>
              $$CachedCamerasTableOrderingComposer($db: db, $table: table),
          createComputedFieldComposer: () =>
              $$CachedCamerasTableAnnotationComposer($db: db, $table: table),
          updateCompanionCallback:
              ({
                Value<String> hubId = const Value.absent(),
                Value<String> id = const Value.absent(),
                Value<int> position = const Value.absent(),
                Value<String> json = const Value.absent(),
                Value<DateTime> updatedAt = const Value.absent(),
                Value<int> rowid = const Value.absent(),
              }) => CachedCamerasCompanion(
                hubId: hubId,
                id: id,
                position: position,
                json: json,
                updatedAt: updatedAt,
                rowid: rowid,
              ),
          createCompanionCallback:
              ({
                required String hubId,
                required String id,
                required int position,
                required String json,
                required DateTime updatedAt,
                Value<int> rowid = const Value.absent(),
              }) => CachedCamerasCompanion.insert(
                hubId: hubId,
                id: id,
                position: position,
                json: json,
                updatedAt: updatedAt,
                rowid: rowid,
              ),
          withReferenceMapper: (p0) => p0
              .map(
                (e) => (
                  e.readTable<$CachedCamerasTable, CachedCameraRow>(table),
                  BaseReferences<
                    _$AppDatabase,
                    $CachedCamerasTable,
                    CachedCameraRow
                  >(db, table, e),
                ),
              )
              .toList(),
          prefetchHooksCallback: null,
        ),
      );
}

typedef $$CachedCamerasTableProcessedTableManager =
    ProcessedTableManager<
      _$AppDatabase,
      $CachedCamerasTable,
      CachedCameraRow,
      $$CachedCamerasTableFilterComposer,
      $$CachedCamerasTableOrderingComposer,
      $$CachedCamerasTableAnnotationComposer,
      $$CachedCamerasTableCreateCompanionBuilder,
      $$CachedCamerasTableUpdateCompanionBuilder,
      (
        CachedCameraRow,
        BaseReferences<_$AppDatabase, $CachedCamerasTable, CachedCameraRow>,
      ),
      CachedCameraRow,
      PrefetchHooks Function()
    >;

class $AppDatabaseManager {
  final _$AppDatabase _db;
  $AppDatabaseManager(this._db);
  $$PairedHubsTableTableManager get pairedHubs =>
      $$PairedHubsTableTableManager(_db, _db.pairedHubs);
  $$CachedCamerasTableTableManager get cachedCameras =>
      $$CachedCamerasTableTableManager(_db, _db.cachedCameras);
}
