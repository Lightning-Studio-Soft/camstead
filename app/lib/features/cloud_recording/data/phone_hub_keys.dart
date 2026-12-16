import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/cloud_recording/data/clip_key_store.dart';

/// Gives the hub inside the app the account's clip keys (ADR 0035,
/// `PUT /v1/cloud-recording/keys`) whenever it starts or becomes the active
/// hub: it keeps them in memory only, and opens the cloud clips the ingest
/// sealed with them. Changes to the keyring are sent by `ClipKeysCubit`.
class PhoneHubKeys {
  PhoneHubKeys({
    required HubSessions sessions,
    required PhoneHub phone,
    required ClipKeyStore store,
    required Future<String?> Function() accountId,
  }) : _sessions = sessions,
       _phone = phone,
       _store = store,
       _accountId = accountId;

  final HubSessions _sessions;
  final PhoneHub _phone;
  final ClipKeyStore _store;
  final Future<String?> Function() _accountId;
  StreamSubscription<PhoneHubInfo>? _starts;
  int? _generation;

  /// Listens from now on (before the hub inside the app first starts).
  void start() {
    if (_starts != null) return;
    _sessions.addListener(_onSessions);
    _starts = _phone.started.listen((_) => unawaited(send()));
  }

  /// A hub was opened (or the demo): only a new one needs the keys.
  void _onSessions() {
    if (_sessions.generation == _generation) return;
    unawaited(send());
  }

  /// Sends this phone's keyring to the active hub when it's the one inside
  /// the app and this phone owns it. True when the hub took it, and it holds
  /// [needing] when given (a clip answered `needs_key`).
  Future<bool> send({String? needing}) async {
    final hub = _sessions.active;
    final id = _sessions.activeHub?.id;
    if (hub == null || _sessions.isDemo || !isPhoneHub(_phone, id)) {
      return false;
    }
    _generation = _sessions.generation;
    if (hub.role != HubRole.owner) return false;
    final account = await _accountId();
    if (account == null) return false;
    final ring = await _store.read(account);
    if (ring == null || (needing != null && !ring.has(needing))) return false;
    final r = await hub.setCloudRecordingKeys(ring.toHub());
    if (r.failureOrNull case final f?) {
      Log.w('clip-keys', 'the hub inside the app did not take the keys: $f');
    }
    return r.isOk;
  }

  void dispose() {
    _sessions.removeListener(_onSessions);
    unawaited(_starts?.cancel());
    _starts = null;
  }
}
