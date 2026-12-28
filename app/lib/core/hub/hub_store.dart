import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/db/daos/hubs_dao.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/remote/ice_store.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:drift/drift.dart';

/// Paired hubs: metadata in drift, device tokens and TURN credentials in the
/// secret store.
class HubStore implements IceStore {
  HubStore({required HubsDao dao, required SecretStore secrets})
    : _dao = dao,
      _secrets = secrets;

  final HubsDao _dao;
  final SecretStore _secrets;

  static String tokenKey(String hubId) => 'hub.$hubId.token';

  /// The hub's ICE servers (`GET /v1/ice`), TURN credentials included.
  static String iceKey(String hubId) => 'hub.$hubId.ice';

  @override
  Future<IceConfig?> read(String hubId) async {
    final raw = await _secrets.read(iceKey(hubId));
    if (raw == null) return null;
    try {
      return IceConfig.fromJson(asJson(jsonDecode(raw)));
    } on Object {
      return null;
    }
  }

  @override
  Future<void> write(String hubId, IceConfig config) =>
      _secrets.write(iceKey(hubId), jsonEncode(config.toJson()));

  Future<List<PairedHub>> all() async => [
    for (final r in await _dao.all()) _fromRow(r),
  ];

  Future<String?> token(String hubId) => _secrets.read(tokenKey(hubId));

  /// Whether this phone still has [hubId]'s token. Only a clear "no" counts:
  /// a read that fails (a locked phone) doesn't mean it's lost.
  Future<bool> hasToken(String hubId) async {
    try {
      return await token(hubId) != null;
    } on Object catch (e) {
      Log.w('hubs', "a hub's token can't be read now", e);
      return true;
    }
  }

  Future<void> save(PairedHub hub, String token) async {
    await _secrets.write(tokenKey(hub.id), token);
    await _dao.upsert(
      PairedHubsCompanion.insert(
        id: hub.id,
        name: hub.name,
        addresses: _list(hub.addresses),
        vpnAddresses: Value(_list(hub.vpnAddresses)),
        helperUrl: Value(hub.helperUrl),
        fingerprint: hub.fingerprint,
        publicKey: hub.publicKey,
        deviceId: hub.deviceId,
        role: hub.role.name,
        lastAddress: Value(hub.lastAddress?.toString()),
        pairedAt: hub.pairedAt,
      ),
    );
  }

  Future<void> setLastAddress(String hubId, HubAddress address) =>
      _dao.setLastAddress(hubId, address.toString());

  /// The addresses and helper learned from the hub (`PairedHub.withReach`).
  Future<void> setReach(PairedHub hub) => _dao.setReach(
    hub.id,
    addresses: _list(hub.addresses),
    vpnAddresses: _list(hub.vpnAddresses),
    helperUrl: hub.helperUrl,
    role: hub.role.name,
  );

  Future<void> rename(String hubId, String name) => _dao.rename(hubId, name);

  static String _list(List<HubAddress> a) =>
      jsonEncode(a.map((a) => a.toString()).toList());

  static List<HubAddress> _parse(String raw) => [
    for (final a in (jsonDecode(raw) as List).cast<String>())
      ?HubAddress.tryParse(a),
  ];

  /// Forgets the hub and its token on this phone.
  Future<void> remove(String hubId) async {
    await _secrets.delete(tokenKey(hubId));
    await _secrets.delete(iceKey(hubId));
    await _dao.remove(hubId);
  }

  static PairedHub _fromRow(PairedHubRow r) => PairedHub(
    id: r.id,
    name: r.name,
    addresses: _parse(r.addresses),
    vpnAddresses: _parse(r.vpnAddresses),
    helperUrl: r.helperUrl,
    fingerprint: r.fingerprint,
    publicKey: r.publicKey,
    deviceId: r.deviceId,
    role: HubRole.fromWire(r.role),
    pairedAt: r.pairedAt,
    lastAddress: r.lastAddress == null
        ? null
        : HubAddress.tryParse(r.lastAddress!),
  );
}
