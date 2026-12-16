import 'dart:async';
import 'dart:math';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/cloud_recording/data/clip_key_store.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum ClipKeysEffect {
  /// Show [ClipKeysState.code]; a new one is kept only after "Saved it".
  showCode,

  /// Ask for the account's recovery code (it opens the cloud's copy).
  askCode,
  enabled,
  disabled,
  rotated,

  /// [ClipKeysState.added] keys came from a file.
  imported,

  /// The file had no key this phone lacked.
  nothingNew,

  /// The cloud's copy opened: this phone has the account's keys.
  restored,
  wrongCode,
  badFile,

  /// The cloud has no copy to restore from.
  noCopy,
  needsSignIn,
  failed,
}

enum ClipKeysBusy { toggle, rotate, import, restore }

class ClipKeysState extends Equatable {
  const ClipKeysState({
    this.available = false,
    this.loading = true,
    this.accountId,
    this.cloudKey,
    this.ring,
    this.hasCopy = false,
    this.busy,
    this.failure,
    this.code,
    this.codeIsNew = false,
    this.added = 0,
    this.effect,
    this.effectId = 0,
    this.effectFailure,
  });

  /// The active hub runs inside this app and the build has accounts: the
  /// only place keys are used (ADR 0035).
  final bool available;
  final bool loading;

  /// The signed-in account; null: signed out.
  final String? accountId;

  /// What the ingest seals with (`GET /v1/recording/clip-key`); null: off.
  final ClipKey? cloudKey;

  /// This phone's keyring for the account.
  final ClipKeyring? ring;

  /// The cloud keeps a sealed copy of the keyring.
  final bool hasCopy;
  final ClipKeysBusy? busy;

  /// Reading the cloud failed.
  final AppFailure? failure;

  /// The recovery code to show.
  final RecoveryCode? code;

  /// [code] was just made: it's kept only once the owner saved it.
  final bool codeIsNew;

  /// New keys from the last import.
  final int added;

  final ClipKeysEffect? effect;
  final int effectId;
  final AppFailure? effectFailure;

  /// "Encrypt with your key" is on: camera uploads are sealed.
  bool get on => cloudKey != null;
  bool get signedIn => accountId != null;

  /// The cloud seals with a key this phone doesn't hold.
  bool get missingKey => on && !(ring?.has(cloudKey!.keyId) ?? false);

  /// ... and its copy in the cloud can bring it here.
  bool get canRestore => missingKey && hasCopy;

  ClipKeysState copyWith({
    bool? loading,
    String? Function()? accountId,
    ClipKey? Function()? cloudKey,
    ClipKeyring? Function()? ring,
    bool? hasCopy,
    ClipKeysBusy? Function()? busy,
    AppFailure? Function()? failure,
    RecoveryCode? Function()? code,
    bool? codeIsNew,
    int? added,
    ClipKeysEffect? effect,
    AppFailure? effectFailure,
  }) => ClipKeysState(
    available: available,
    loading: loading ?? this.loading,
    accountId: accountId == null ? this.accountId : accountId(),
    cloudKey: cloudKey == null ? this.cloudKey : cloudKey(),
    ring: ring == null ? this.ring : ring(),
    hasCopy: hasCopy ?? this.hasCopy,
    busy: busy == null ? this.busy : busy(),
    failure: failure == null ? this.failure : failure(),
    code: code == null ? this.code : code(),
    codeIsNew: codeIsNew ?? this.codeIsNew,
    added: added ?? this.added,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    effectFailure: effectFailure,
  );

  @override
  List<Object?> get props => [
    available,
    loading,
    accountId,
    cloudKey,
    ring,
    hasCopy,
    busy,
    failure,
    code,
    codeIsNew,
    added,
    effect,
    effectId,
    effectFailure,
  ];
}

/// "Encrypt with your key" (Phone only, owner; ADR 0035,
/// contracts/recording.md → Encrypted with your key).
///
/// Turning it on makes the account's first X25519 key pair on this phone
/// and gives the cloud only its public key; the keyring stays in the
/// keychain (iCloud Keychain on iOS). The cloud also keeps the keyring
/// sealed with a key from the account's recovery code, made here the first
/// time and shown to be saved, so a new phone with the code gets every key
/// back. "New key" rotates; "Save key file" and "Import key file" move keys
/// by hand. The hub inside the app gets the keyring after every change.
class ClipKeysCubit extends Cubit<ClipKeysState> {
  ClipKeysCubit({
    required RecordingCloud cloud,
    required ClipKeyStore store,
    required RecoveryCodes codes,
    required Future<String?> Function() accountId,
    required Sharer sharer,
    Future<void> Function(ClipKeyring ring)? toHub,
    bool available = true,
    Random? random,
  }) : _cloud = cloud,
       _store = store,
       _codes = codes,
       _accountId = accountId,
       _sharer = sharer,
       _toHub = toHub,
       _random = random ?? Random.secure(),
       super(ClipKeysState(available: available));

  final RecordingCloud _cloud;
  final ClipKeyStore _store;
  final RecoveryCodes _codes;
  final Future<String?> Function() _accountId;
  final Sharer _sharer;
  final Future<void> Function(ClipKeyring ring)? _toHub;
  final Random _random;

  /// What waits for the recovery code (shown or typed).
  Future<void> Function(RecoveryCode code)? _afterCode;

  /// The name "Save key file" shares it under.
  static const keyFileName = 'camstead-clip-keys.txt';

  /// Reads the cloud's key and copy and this phone's keyring. A phone that
  /// lacks the key the cloud seals with restores the copy with the
  /// keychain's recovery code; without one, it asks for it ([prompt]) when
  /// it has no keys at all.
  Future<void> load({bool prompt = true}) async {
    if (!state.available) {
      emit(state.copyWith(loading: false));
      return;
    }
    final account = await _accountId();
    if (isClosed) return;
    if (account == null) {
      emit(state.copyWith(loading: false, accountId: () => null));
      return;
    }
    final (key, copy, ring) = await (
      _cloud.clipKey(),
      _cloud.clipKeys(),
      _store.read(account),
    ).wait;
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        accountId: () => account,
        cloudKey: () => key.valueOrNull,
        ring: () => ring,
        hasCopy: copy.valueOrNull != null,
        failure: () => key.failureOrNull,
      ),
    );
    // The hub inside the app forgets them when it restarts.
    if (ring != null) await _sendToHub(ring);
    final sealed = copy.valueOrNull;
    if (isClosed || !state.canRestore || sealed == null) return;
    final code = await _codes.read(account);
    if (isClosed) return;
    if (code != null && await _restore(code, sealed)) return;
    if (prompt && ring == null && !isClosed) _ask(null);
  }

  Future<void> setEnabled({required bool on}) async {
    if (state.busy != null || state.loading || on == state.on) return;
    final account = state.accountId;
    if (account == null) {
      emit(state.copyWith(effect: ClipKeysEffect.needsSignIn));
      return;
    }
    if (on) {
      await _withCode(_turnOn);
      return;
    }
    emit(state.copyWith(busy: () => ClipKeysBusy.toggle));
    final r = await _cloud.deleteClipKey();
    if (isClosed) return;
    emit(
      r.when(
        ok: (_) => state.copyWith(
          busy: () => null,
          cloudKey: () => null,
          effect: ClipKeysEffect.disabled,
        ),
        err: _failed,
      ),
    );
  }

  Future<void> _turnOn(RecoveryCode code) async {
    final account = state.accountId!;
    emit(state.copyWith(busy: () => ClipKeysBusy.toggle));
    final ring =
        state.ring ?? ClipKeyring([await ClipKeyPair.generate(_random)]);
    final kept = await _keep(account, code, ring);
    if (kept == null || isClosed) return;
    final r = await _cloud.setClipKey(
      ClipKeyRequest(publicKey: kept.current.publicKey),
    );
    if (isClosed) return;
    emit(
      r.when(
        ok: (key) => state.copyWith(
          busy: () => null,
          cloudKey: () => key,
          hasCopy: true,
          effect: ClipKeysEffect.enabled,
        ),
        err: _failed,
      ),
    );
  }

  /// "New key": new clips are sealed with a new pair; the old ones stay in
  /// the keyring (and the cloud's copy), so older clips still open.
  Future<void> rotate() async {
    if (state.busy != null || !state.on) return;
    final account = state.accountId;
    if (account == null) return;
    await _withCode((code) async {
      emit(state.copyWith(busy: () => ClipKeysBusy.rotate));
      final key = await ClipKeyPair.generate(_random);
      final ring = state.ring?.add(key) ?? ClipKeyring([key]);
      final kept = await _keep(account, code, ring);
      if (kept == null || isClosed) return;
      final r = await _cloud.setClipKey(
        ClipKeyRequest(publicKey: key.publicKey),
      );
      if (isClosed) return;
      emit(
        r.when(
          ok: (k) => state.copyWith(
            busy: () => null,
            cloudKey: () => k,
            effect: ClipKeysEffect.rotated,
          ),
          err: _failed,
        ),
      );
    });
  }

  /// "Import key file": adds the file's keys this phone lacks (by key id).
  /// The key the cloud seals with stays current when it's among them.
  Future<void> import(String? text) async {
    if (text == null || state.busy != null) return;
    final account = state.accountId;
    if (account == null) {
      emit(state.copyWith(effect: ClipKeysEffect.needsSignIn));
      return;
    }
    final theirs = await ClipKeyring.parse(text);
    if (isClosed) return;
    if (theirs == null) {
      emit(state.copyWith(effect: ClipKeysEffect.badFile));
      return;
    }
    final added = state.ring?.newIn(theirs) ?? theirs.keys.length;
    if (added == 0) {
      emit(state.copyWith(effect: ClipKeysEffect.nothingNew));
      return;
    }
    emit(state.copyWith(busy: () => ClipKeysBusy.import));
    var ring = ClipKeyring.merged(state.ring, theirs);
    if (state.cloudKey case final k?) ring = ring.withCurrent(k.keyId);
    // Without the code here, the cloud's copy keeps what it had: the keys
    // that came in are in the file the owner has.
    final code = await _codes.read(account);
    final kept = await _keep(account, code, ring);
    if (kept == null || isClosed) return;
    emit(
      state.copyWith(
        busy: () => null,
        added: added,
        effect: ClipKeysEffect.imported,
      ),
    );
  }

  /// "Save key file": the keyring as a text file through the share sheet.
  Future<void> saveKeyFile() async {
    final ring = state.ring;
    if (ring == null) return;
    await _sharer.shareTextFile(ring.toKeyFile(), name: keyFileName);
  }

  /// Brings the cloud's copy here: with the keychain's recovery code, else
  /// the one the owner types ([ClipKeysEffect.askCode]).
  Future<void> restore() async {
    if (state.busy != null) return;
    final account = state.accountId;
    if (account == null) {
      emit(state.copyWith(effect: ClipKeysEffect.needsSignIn));
      return;
    }
    emit(state.copyWith(busy: () => ClipKeysBusy.restore));
    final copy = await _copy();
    if (copy == null || isClosed) return;
    final code = await _codes.read(account);
    if (isClosed) return;
    if (code != null && await _restore(code, copy)) {
      if (!isClosed) emit(state.copyWith(busy: () => null));
      return;
    }
    if (isClosed) return;
    emit(state.copyWith(busy: () => null));
    _ask(null);
  }

  /// The recovery code typed in the sheet: it has to open the cloud's copy,
  /// whose keys then come here; then what asked for it goes on.
  Future<void> codeEntered(String text) async {
    final then = _afterCode;
    _afterCode = null;
    if (state.busy != null) return;
    final account = state.accountId;
    if (account == null) return;
    final code = RecoveryCode.tryParse(text);
    if (code == null) {
      emit(state.copyWith(effect: ClipKeysEffect.wrongCode));
      return;
    }
    emit(state.copyWith(busy: () => ClipKeysBusy.restore));
    final copy = await _copy();
    if (copy == null || isClosed) return;
    if (!await _restore(code, copy)) {
      if (!isClosed) {
        emit(
          state.copyWith(busy: () => null, effect: ClipKeysEffect.wrongCode),
        );
      }
      return;
    }
    if (isClosed) return;
    emit(state.copyWith(busy: () => null));
    if (then != null) await then(code);
  }

  /// "Saved it": keeps the new code, then goes on with it.
  Future<void> codeSaved() async {
    final code = state.code;
    final account = state.accountId;
    final then = _afterCode;
    _afterCode = null;
    if (!state.codeIsNew || code == null || account == null) return;
    await _codes.save(account, code);
    if (isClosed) return;
    emit(state.copyWith(code: () => null, codeIsNew: false));
    if (then != null) await then(code);
  }

  /// A code sheet closed without an answer: nothing changes.
  void codeDismissed() {
    _afterCode = null;
    if (state.codeIsNew) {
      emit(state.copyWith(code: () => null, codeIsNew: false));
    }
  }

  /// Runs [then] with the account's recovery code: this phone's; else the
  /// one the owner types when the cloud has a copy (the account has a
  /// code); else a new one, shown to be saved.
  Future<void> _withCode(Future<void> Function(RecoveryCode code) then) async {
    final account = state.accountId!;
    final code = await _codes.read(account);
    if (isClosed) return;
    if (code != null) {
      await then(code);
      return;
    }
    // Asked again: a code made while the cloud's answer is unknown could
    // replace the account's (iCloud Keychain syncs it).
    emit(state.copyWith(busy: () => ClipKeysBusy.toggle));
    final copy = await _cloud.clipKeys();
    if (isClosed) return;
    switch (copy) {
      case Err(:final failure):
        emit(_failed(failure));
      case Ok(value: final _?):
        emit(state.copyWith(busy: () => null, hasCopy: true));
        _ask(then);
      case Ok():
        _afterCode = then;
        emit(
          state.copyWith(
            busy: () => null,
            hasCopy: false,
            code: () => RecoveryCode.generate(_random),
            codeIsNew: true,
            effect: ClipKeysEffect.showCode,
          ),
        );
    }
  }

  void _ask(Future<void> Function(RecoveryCode code)? then) {
    _afterCode = then;
    emit(state.copyWith(effect: ClipKeysEffect.askCode));
  }

  /// The cloud's copy, or null after emitting why there's none.
  Future<ClipKeys?> _copy() async {
    final r = await _cloud.clipKeys();
    if (isClosed) return null;
    switch (r) {
      case Err(:final failure):
        emit(_failed(failure));
        return null;
      case Ok(value: final copy?):
        return copy;
      case Ok():
        emit(
          state.copyWith(
            busy: () => null,
            hasCopy: false,
            effect: ClipKeysEffect.noCopy,
          ),
        );
        return null;
    }
  }

  /// Opens [copy] with [code] and merges its keys into this phone's (the
  /// key the cloud seals with becomes current). False when the code isn't
  /// the one it was sealed with.
  Future<bool> _restore(RecoveryCode code, ClipKeys copy) async {
    final account = state.accountId!;
    final seal = await ClipKeysSeal.derive(code, account);
    if (seal.id != copy.codeKeyId) return false;
    final text = await seal.open(copy.sealed);
    final theirs = text == null ? null : await ClipKeyring.parse(text);
    if (theirs == null || isClosed) return false;
    var ring = ClipKeyring.merged(state.ring, theirs);
    if (state.cloudKey case final k?) ring = ring.withCurrent(k.keyId);
    await _store.save(account, ring);
    // The code that opened it is the account's, here too.
    if (await _codes.read(account) == null) await _codes.save(account, code);
    await _sendToHub(ring);
    if (isClosed) return true;
    emit(
      state.copyWith(
        ring: () => ring,
        hasCopy: true,
        effect: ClipKeysEffect.restored,
      ),
    );
    return true;
  }

  /// Keeps [ring] on this phone, gives it to the hub inside the app, and
  /// (with the [code]) updates the cloud's copy, merged first with the keys
  /// other phones put there. Null after emitting a failure of the copy.
  Future<ClipKeyring?> _keep(
    String account,
    RecoveryCode? code,
    ClipKeyring ring,
  ) async {
    var next = ring;
    await _store.save(account, next);
    if (isClosed) return null;
    emit(state.copyWith(ring: () => next));
    await _sendToHub(next);
    if (code == null || isClosed) return next;
    final seal = await ClipKeysSeal.derive(code, account);
    final copy = (await _cloud.clipKeys()).valueOrNull;
    if (copy != null && copy.codeKeyId == seal.id) {
      final text = await seal.open(copy.sealed);
      final theirs = text == null ? null : await ClipKeyring.parse(text);
      if (theirs != null && next.newIn(theirs) > 0) {
        next = next.merge(theirs);
        await _store.save(account, next);
        await _sendToHub(next);
      }
    }
    final r = await _cloud.putClipKeys(
      ClipKeysRequest(
        sealed: await seal.seal(next.toKeyFile(), _random),
        codeKeyId: seal.id,
      ),
    );
    if (isClosed) return null;
    switch (r) {
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: () => null,
            ring: () => next,
            effect: ClipKeysEffect.failed,
            effectFailure: failure,
          ),
        );
        return null;
      case Ok():
        emit(state.copyWith(ring: () => next, hasCopy: true));
        return next;
    }
  }

  Future<void> _sendToHub(ClipKeyring ring) async {
    final send = _toHub;
    if (send == null) return;
    try {
      await send(ring);
    } on Object catch (e) {
      Log.w('clip-keys', 'the hub did not take the keys', e);
    }
  }

  ClipKeysState _failed(AppFailure f) => state.copyWith(
    busy: () => null,
    effect: ClipKeysEffect.failed,
    effectFailure: f,
  );
}
