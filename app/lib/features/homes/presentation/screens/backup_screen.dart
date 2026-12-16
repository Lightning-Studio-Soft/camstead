import 'dart:async';

import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/features/homes/presentation/cubit/backup_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/features/homes/presentation/widgets/plus.dart';
import 'package:camstead/features/homes/presentation/widgets/recovery_code_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

/// Settings → Hub → Backup (owner; contracts/homes.md §4).
class BackupScreen extends StatelessWidget {
  const BackupScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) => GetIt.I<BackupCubit>(param1: hub)..load().ignore(),
      child: HubLinkScope(hub: hub, child: const BackupView()),
    ),
  );
}

/// Encrypted backup to the cloud (Plus) with the account's recovery code,
/// and Restore on a fresh hub. Under a [BackupCubit].
class BackupView extends StatelessWidget {
  const BackupView({super.key});

  Future<void> _showCode(BuildContext context, BackupState s) async {
    final cubit = context.read<BackupCubit>();
    final code = s.code;
    if (code == null) return;
    final saved = await showRecoveryCode(context, code, isNew: s.codeIsNew);
    if (!s.codeIsNew) return;
    await (saved ? cubit.codeSaved() : Future<void>.sync(cubit.codeDismissed));
  }

  Future<void> _restore(BuildContext context, BackupMeta b) async {
    final cubit = context.read<BackupCubit>();
    final code = await showCsTextSheet(
      context,
      title: context.l10n.homesRestoreSheet(b.hubName),
      label: context.l10n.homesCodeLabel,
      actionLabel: context.l10n.homesRestoreAction,
      initial: cubit.state.storedCode?.grouped ?? '',
      capitalization: TextCapitalization.characters,
      fieldKey: const Key('backup.codeField'),
      actionKey: const Key('backup.restoreGo'),
    );
    if (code != null) await cubit.restore(b, code);
  }

  /// Off: the owner says what becomes of the cloud's copy. Closing the
  /// sheet changes nothing.
  Future<void> _turnOff(BuildContext context, BackupState s) async {
    final cubit = context.read<BackupCubit>();
    if (!s.mayHaveCopy) {
      await cubit.turnOff(deleteCopy: false);
      return;
    }
    final l = context.l10n;
    final delete = await showCsSheet<bool>(
      context,
      title: l.homesBackupOffTitle,
      builder: (_) => CsConfirmBody(
        helper: l.homesBackupOffHelper,
        confirmLabel: l.homesCopyDelete,
        cancelLabel: l.homesCopyKeep,
        confirmKey: const Key('backup.offDelete'),
      ),
    );
    if (delete != null) await cubit.turnOff(deleteCopy: delete);
  }

  Future<void> _deleteCopy(BuildContext context) async {
    final cubit = context.read<BackupCubit>();
    final l = context.l10n;
    final ok = await showCsConfirm(
      context,
      title: l.homesCopyTitle,
      helper: l.homesCopyHelper,
      confirmLabel: l.homesCopyDelete,
      cancelLabel: l.homesCopyKeep,
      confirmKey: const Key('backup.copyDelete'),
    );
    if (ok) await cubit.deleteCopy();
  }

  Future<void> _signIn(BuildContext context) async {
    final cubit = context.read<BackupCubit>();
    CsToast.show(context, context.l10n.homesSignInFirst);
    await context.push(AccountPaths.account);
    if (!cubit.isClosed) await cubit.load();
  }

  String _status(AppLocalizations l, BackupState s, String locale) {
    final b = s.settings;
    final now = GetIt.I<AppClock>().now();
    return switch (b?.lastError) {
      BackupError.planRequired => l.homesNeedsPlus,
      BackupError.notLinked => l.homesLinkFirst,
      BackupError.tooLarge => l.homesBackupTooLarge,
      BackupError.cloudUnreachable => l.errorCloudUnreachable,
      _ when b?.lastAt != null => l.homesBackupLast(
        timeAgo(l, b!.lastAt!, now, locale),
      ),
      _ => l.homesBackupNever,
    };
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    return BlocConsumer<BackupCubit, BackupState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case BackupEffect.showCode:
            unawaited(_showCode(context, s));
          case BackupEffect.enabled:
            CsToast.show(context, l.homesBackupOn, kind: CsToastKind.success);
          case BackupEffect.disabled:
            CsToast.show(context, l.homesBackupOff);
          case BackupEffect.backedUp:
            CsToast.show(context, l.homesBackedUp, kind: CsToastKind.success);
          case BackupEffect.restored:
            CsToast.show(context, l.homesRestored, kind: CsToastKind.success);
            context.go(AppRoutes.cameras);
          case BackupEffect.needsSignIn:
            unawaited(_signIn(context));
          case BackupEffect.copyDeleted:
            CsToast.show(context, l.homesCopyDeleted);
          case BackupEffect.noCopy:
            CsToast.show(context, l.homesCopyNone);
          case BackupEffect.failed:
            showFailure(context, s.effectFailure);
          case null:
            break;
        }
      },
      builder: (context, s) {
        final cubit = context.read<BackupCubit>();
        final linked = s.linked ?? false;
        final needsPlus = plusGate().needsPlus(
          PlusFeature.hubBackup,
          refused: s.needsPlus,
          // A backup that went up proves the hub's owner has it.
          confirmed:
              s.settings?.lastAt != null && s.settings?.lastError == null,
        );
        return Scaffold(
          appBar: CsAppBar(title: Text(l.homesBackup)),
          body: s.loading
              ? Padding(
                  padding: const EdgeInsets.all(CsSpace.screen),
                  child: CsSkeleton(height: 140, radius: t.radii.cardBr),
                )
              : ListView(
                  key: const Key('backup.list'),
                  padding: CsLayout.inset(
                    context,
                    const EdgeInsets.fromLTRB(
                      CsSpace.screen,
                      CsSpace.s8,
                      CsSpace.screen,
                      CsSpace.s40,
                    ),
                  ),
                  children: [
                    // "Link the hub first" with the way to do it.
                    HubLinkCard(onLinked: () => unawaited(cubit.load())),
                    CsEntrance(
                      child: CsGroup(
                        children: [
                          CsSwitchRow(
                            key: const Key('backup.switch'),
                            icon: CsIconsFill.cloudArrowUp,
                            title: l.homesBackupSwitch,
                            subtitle: !linked
                                ? l.homesLinkFirst
                                : !s.signedIn
                                ? l.homesSignInFirst
                                : needsPlus
                                ? l.homesNeedsPlus
                                : _status(l, s, locale),
                            value: s.enabled,
                            onChanged: (linked || s.enabled) && s.busy == null
                                ? (on) => unawaited(
                                    on ? cubit.turnOn() : _turnOff(context, s),
                                  )
                                : null,
                          ),
                          if (s.storedCode != null)
                            CsRow(
                              key: const Key('backup.code'),
                              icon: CsIconsFill.key,
                              title: l.homesRecoveryCode,
                              onTap: () => unawaited(cubit.showCode()),
                            ),
                          if (s.copy case final copy? when !s.enabled)
                            CsRow(
                              key: const Key('backup.copy'),
                              icon: CsIconsFill.cloud,
                              title: l.homesCopy,
                              subtitle: _copyDates(l, copy, locale),
                              value: l.homesCopyDeleteShort,
                              showChevron: false,
                              onTap: s.busy == null
                                  ? () => unawaited(_deleteCopy(context))
                                  : null,
                            ),
                        ],
                      ),
                    ),
                    CsFootnote(l.homesBackupHelper),
                    if (needsPlus)
                      const GetPlusButton(buttonKey: Key('backup.plus')),
                    if (s.enabled && !needsPlus) ...[
                      const SizedBox(height: CsSpace.s16),
                      CsButton.secondary(
                        key: const Key('backup.now'),
                        label: l.homesBackUp,
                        icon: CsIconsFill.cloudArrowUp,
                        loading: s.busy == BackupBusy.now,
                        onPressed: s.busy == null
                            ? () => unawaited(cubit.backUpNow())
                            : null,
                      ),
                    ],
                    if (s.canRestore) ...[
                      CsSectionHeader(title: l.homesRestoreSection),
                      _Restore(
                        state: s,
                        locale: locale,
                        onPick: (b) => unawaited(_restore(context, b)),
                      ),
                    ],
                  ],
                ),
        );
      },
    );
  }
}

/// When a backup was made and, once it's running out, until when it stays.
String _copyDates(AppLocalizations l, BackupMeta b, String locale) => joinDot([
  DateFormat.yMMMd(locale).format(b.uploadedAt.toLocal()),
  if (b.restorableUntil case final until?)
    l.homesRestorableUntil(DateFormat.MMMd(locale).format(until.toLocal())),
]);

class _Restore extends StatelessWidget {
  const _Restore({
    required this.state,
    required this.locale,
    required this.onPick,
  });

  final BackupState state;
  final String locale;
  final void Function(BackupMeta backup) onPick;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<BackupCubit>();
    final backups = state.backups;
    final restoring = state.busy == BackupBusy.restore;
    return CsEntrance(
      index: 1,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (backups == null)
            CsButton.secondary(
              key: const Key('backup.find'),
              label: l.homesFindBackups,
              icon: CsIconsFill.cloudArrowDown,
              loading: state.busy == BackupBusy.backups,
              onPressed: state.busy == null
                  ? () => unawaited(cubit.loadBackups())
                  : null,
            )
          else if (backups.isEmpty)
            CsFootnote(l.homesNoBackups)
          else
            CsGroup(
              children: [
                for (final b in backups)
                  CsRow(
                    key: Key('backup.pick.${b.hubId}'),
                    icon: CsIconsFill.houseLine,
                    title: b.hubName,
                    subtitle: joinDot([
                      l.homesBackupCameras(b.cameras),
                      _copyDates(l, b, locale),
                    ]),
                    trailing: restoring
                        ? SizedBox.square(
                            dimension: CsSpace.s20,
                            child: CircularProgressIndicator(
                              strokeWidth: 2.4,
                              color: t.colors.primary,
                            ),
                          )
                        : null,
                    onTap: state.busy == null ? () => onPick(b) : null,
                  ),
              ],
            ),
          if (state.restoreFailure != null)
            Padding(
              padding: const EdgeInsets.only(top: CsSpace.s12),
              child: Text(
                failureText(l, state.restoreFailure),
                key: const Key('backup.restoreError'),
                style: t.text.body.copyWith(color: t.colors.danger),
              ),
            ),
          CsFootnote(l.homesRestoreFresh),
        ],
      ),
    );
  }
}
