import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum BackupEffect {
  /// Show [BackupState.code]; when [BackupState.codeIsNew], backups start
  /// only after "Saved it".
  showCode,
  enabled,
  disabled,
  backedUp,

  /// The cloud's copy is gone.
  copyDeleted,

  /// The signed-in account has no copy of this hub (it's another
  /// account's, or it was gone already).
  noCopy,

  /// The hub took the backup and restarts as the old hub.
  restored,
  needsSignIn,
  failed,
}

enum BackupBusy { toggle, now, backups, restore, copy }

class BackupState extends Equatable {
  const BackupState({
    this.loading = true,
    this.settings,
    this.linked,
    this.accountId,
    this.cameraCount,
    this.busy,
    this.failure,
    this.code,
    this.codeIsNew = false,
    this.storedCode,
    this.backups,
    this.copy,
    this.restoreFailure,
    this.effect,
    this.effectId = 0,
    this.effectFailure,
  });

  final bool loading;
  final BackupSettings? settings;

  /// The hub is linked to an account (backups need it); null: unknown.
  final bool? linked;

  /// The signed-in account; null: signed out.
  final String? accountId;

  /// The hub's cameras: restoring needs a hub with none.
  final int? cameraCount;
  final BackupBusy? busy;
  final AppFailure? failure;

  /// The recovery code to show.
  final RecoveryCode? code;

  /// [code] was just made: it's only kept once the owner saved it.
  final bool codeIsNew;

  /// This phone's code for the account, to fill in when restoring.
  final RecoveryCode? storedCode;

  /// The account's backups, once asked for (restore).
  final List<BackupMeta>? backups;

  /// What the cloud keeps of this hub while its backups are off; null: none
  /// (or not known).
  final BackupMeta? copy;
  final AppFailure? restoreFailure;

  final BackupEffect? effect;
  final int effectId;
  final AppFailure? effectFailure;

  bool get enabled => settings?.enabled ?? false;
  bool get signedIn => accountId != null;

  /// A backup went up once: turning them off asks about the cloud's copy.
  bool get mayHaveCopy => settings?.lastAt != null;

  /// The account's plan doesn't include backups.
  bool get needsPlus => settings?.lastError == BackupError.planRequired;

  /// A fresh hub, and an account to restore from.
  bool get canRestore => cameraCount == 0 && signedIn;

  BackupState copyWith({
    bool? loading,
    BackupSettings? settings,
    bool? linked,
    String? Function()? accountId,
    int? cameraCount,
    BackupBusy? Function()? busy,
    AppFailure? Function()? failure,
    RecoveryCode? Function()? code,
    bool? codeIsNew,
    RecoveryCode? Function()? storedCode,
    List<BackupMeta>? backups,
    BackupMeta? Function()? copy,
    AppFailure? Function()? restoreFailure,
    BackupEffect? effect,
    AppFailure? effectFailure,
  }) => BackupState(
    loading: loading ?? this.loading,
    settings: settings ?? this.settings,
    linked: linked ?? this.linked,
    accountId: accountId == null ? this.accountId : accountId(),
    cameraCount: cameraCount ?? this.cameraCount,
    busy: busy == null ? this.busy : busy(),
    failure: failure == null ? this.failure : failure(),
    code: code == null ? this.code : code(),
    codeIsNew: codeIsNew ?? this.codeIsNew,
    storedCode: storedCode == null ? this.storedCode : storedCode(),
    backups: backups ?? this.backups,
    copy: copy == null ? this.copy : copy(),
    restoreFailure: restoreFailure == null
        ? this.restoreFailure
        : restoreFailure(),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    effectFailure: effectFailure,
  );

  @override
  List<Object?> get props => [
    loading,
    settings,
    linked,
    accountId,
    cameraCount,
    busy,
    failure,
    code,
    codeIsNew,
    storedCode,
    backups,
    copy,
    restoreFailure,
    effect,
    effectId,
    effectFailure,
  ];
}

/// Settings → Hub → Backup (owner, Plus; contracts/homes.md §4, ADR 0028).
///
/// Turning backups on gives the hub its key `K`, derived on this phone from
/// the account's recovery code (made here the first time, shown once to be
/// saved); the code itself never leaves the phone. On a fresh hub, Restore
/// downloads a backup, checks the code against its key id, and hands the
/// backup and its key to the hub, which restarts as the old hub.
class BackupCubit extends Cubit<BackupState> {
  BackupCubit({
    required HubRepository hub,
    required HomesRepository homes,
    required RecoveryCodes codes,
    required Future<String?> Function() accountId,
    required Future<void> Function(RestoreResponse restored) swap,
  }) : _hub = hub,
       _homes = homes,
       _codes = codes,
       _accountId = accountId,
       _swap = swap,
       super(const BackupState());

  final HubRepository _hub;
  final HomesRepository _homes;
  final RecoveryCodes _codes;
  final Future<String?> Function() _accountId;
  final Future<void> Function(RestoreResponse restored) _swap;

  Future<void> load() async {
    final results = await (
      _hub.backup(),
      _hub.accountLink(),
      _hub.hub(),
      _accountId(),
    ).wait;
    if (isClosed) return;
    final (backup, link, info, account) = results;
    final stored = account == null ? null : await _codes.read(account);
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        settings: backup.valueOrNull,
        linked: link.valueOrNull?.linked,
        accountId: () => account,
        cameraCount: info.valueOrNull?.cameraCount,
        failure: () => backup.failureOrNull,
        storedCode: () => stored,
      ),
    );
    await _findCopy();
  }

  /// With backups off, what the cloud still keeps of this hub.
  Future<void> _findCopy() async {
    if (state.enabled || !state.mayHaveCopy || !state.signedIn) {
      if (state.copy != null) emit(state.copyWith(copy: () => null));
      return;
    }
    final r = await _homes.backups();
    if (isClosed || state.enabled) return;
    // Unknown (offline): what was known stays.
    if (r case Ok(:final value)) {
      emit(
        state.copyWith(
          copy: () => value.where((b) => b.hubId == _hub.hubId).firstOrNull,
        ),
      );
    }
  }

  /// Turns backups off. The cloud's copy is the owner's choice: with
  /// [deleteCopy] it's deleted once the hub has stopped, else it stays and
  /// the screen shows it.
  Future<void> turnOff({required bool deleteCopy}) async {
    if (state.busy != null) return;
    await _set(
      const BackupRequest(enabled: false),
      deleteCopy ? null : BackupEffect.disabled,
    );
    if (isClosed || state.enabled || state.settings == null) return;
    if (deleteCopy && state.effect != BackupEffect.failed) {
      await this.deleteCopy();
    } else {
      await _findCopy();
    }
  }

  /// Deletes what the cloud keeps of this hub.
  Future<void> deleteCopy() async {
    if (state.busy != null) return;
    if (!state.signedIn) {
      emit(state.copyWith(effect: BackupEffect.needsSignIn));
      return;
    }
    emit(state.copyWith(busy: () => BackupBusy.copy));
    final r = await _homes.deleteBackup(_hub.hubId);
    if (isClosed) return;
    switch (r) {
      case Ok():
        emit(
          state.copyWith(
            busy: () => null,
            copy: () => null,
            effect: BackupEffect.copyDeleted,
          ),
        );
      case Err(:final failure) when failure.kind == FailureKind.notFound:
        emit(
          state.copyWith(
            busy: () => null,
            copy: () => null,
            effect: BackupEffect.noCopy,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: () => null,
            effect: BackupEffect.failed,
            effectFailure: failure,
          ),
        );
        // Still there: the row to try again from.
        await _findCopy();
    }
  }

  Future<void> turnOn() async {
    if (state.busy != null) return;
    final account = state.accountId;
    if (account == null) {
      emit(state.copyWith(effect: BackupEffect.needsSignIn));
      return;
    }
    final code = await _codes.read(account);
    if (isClosed) return;
    if (code == null) {
      emit(
        state.copyWith(
          code: RecoveryCode.generate,
          codeIsNew: true,
          effect: BackupEffect.showCode,
        ),
      );
      return;
    }
    await _turnOn(code);
  }

  /// "Saved it": keeps the new code, then turns backups on with it.
  Future<void> codeSaved() async {
    final code = state.code;
    final account = state.accountId;
    if (!state.codeIsNew || code == null || account == null) return;
    await _codes.save(account, code);
    if (isClosed) return;
    emit(state.copyWith(codeIsNew: false, storedCode: () => code));
    await _turnOn(code);
  }

  /// Closed without saving: nothing kept, backups stay off.
  void codeDismissed() {
    if (state.codeIsNew) {
      emit(state.copyWith(code: () => null, codeIsNew: false));
    }
  }

  Future<void> _turnOn(RecoveryCode code) async {
    final key = await BackupKey.derive(code, _hub.hubId);
    if (isClosed) return;
    await _set(
      BackupRequest(enabled: true, key: key.key),
      BackupEffect.enabled,
    );
  }

  Future<void> _set(BackupRequest request, BackupEffect? done) async {
    emit(state.copyWith(busy: () => BackupBusy.toggle));
    final r = await _hub.setBackup(request);
    if (isClosed) return;
    emit(
      r.when(
        ok: (s) => state.copyWith(busy: () => null, settings: s, effect: done),
        err: (f) => state.copyWith(
          busy: () => null,
          effect: BackupEffect.failed,
          effectFailure: f,
        ),
      ),
    );
  }

  Future<void> backUpNow() async {
    if (state.busy != null) return;
    emit(state.copyWith(busy: () => BackupBusy.now));
    final r = await _hub.backupNow();
    if (isClosed) return;
    emit(
      r.when(
        ok: (s) => state.copyWith(
          busy: () => null,
          settings: s,
          effect: s.lastError == null ? BackupEffect.backedUp : null,
        ),
        err: (f) => state.copyWith(
          busy: () => null,
          effect: BackupEffect.failed,
          effectFailure: f,
        ),
      ),
    );
  }

  /// Shows this phone's code for the account again.
  Future<void> showCode() async {
    final account = state.accountId;
    if (account == null) return;
    final code = await _codes.read(account);
    if (isClosed || code == null) return;
    emit(
      state.copyWith(
        code: () => code,
        codeIsNew: false,
        effect: BackupEffect.showCode,
      ),
    );
  }

  /// The account's backups, for Restore.
  Future<void> loadBackups() async {
    if (state.busy != null) return;
    emit(
      state.copyWith(
        busy: () => BackupBusy.backups,
        restoreFailure: () => null,
      ),
    );
    final r = await _homes.backups();
    if (isClosed) return;
    emit(
      state.copyWith(
        busy: () => null,
        backups: r.valueOrNull,
        restoreFailure: () => r.failureOrNull,
      ),
    );
  }

  /// Restores [backup] with the recovery code typed (or this phone's).
  /// A code that doesn't give the backup's key id is refused here, before
  /// anything is downloaded or sent.
  Future<void> restore(BackupMeta backup, String codeText) async {
    if (state.busy != null) return;
    final code = RecoveryCode.tryParse(codeText);
    const wrong = AppFailure(FailureKind.invalidRequest, code: 'bad_backup');
    if (code == null) {
      emit(state.copyWith(restoreFailure: () => wrong));
      return;
    }
    emit(
      state.copyWith(
        busy: () => BackupBusy.restore,
        restoreFailure: () => null,
      ),
    );
    final key = await BackupKey.derive(code, backup.hubId);
    if (isClosed) return;
    if (key.id != backup.keyId) {
      emit(state.copyWith(busy: () => null, restoreFailure: () => wrong));
      return;
    }
    final full = await _homes.backup(backup.hubId);
    if (isClosed) return;
    final sealed = full.valueOrNull?.sealed;
    if (sealed == null) {
      emit(
        state.copyWith(
          busy: () => null,
          restoreFailure: () =>
              full.failureOrNull ?? const AppFailure(FailureKind.notFound),
        ),
      );
      return;
    }
    final r = await _hub.restore(
      RestoreRequest(hubId: backup.hubId, sealed: sealed, key: key.key),
    );
    if (isClosed) return;
    switch (r) {
      case Err(:final failure):
        emit(state.copyWith(busy: () => null, restoreFailure: () => failure));
      case Ok(:final value):
        // The code that opened it is the account's from now on, here too.
        final account = state.accountId;
        if (account != null && state.storedCode == null) {
          await _codes.save(account, code);
        }
        if (isClosed) return;
        emit(state.copyWith(busy: () => null, effect: BackupEffect.restored));
        // Last: swapping the pairing rebuilds every screen of this hub.
        await _swap(value);
    }
  }
}
