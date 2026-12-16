import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/cloud_recording/data/key_file_picker.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/clip_keys_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/recovery_code_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Toasts and sheets for a [ClipKeysCubit] (the recovery code to save or to
/// type). [onKeys] runs when keys came to this phone (a clip can play now).
class ClipKeysEffects extends StatelessWidget {
  const ClipKeysEffects({required this.child, this.onKeys, super.key});

  final Widget child;
  final VoidCallback? onKeys;

  Future<void> _showCode(BuildContext context, ClipKeysState s) async {
    final cubit = context.read<ClipKeysCubit>();
    final code = s.code;
    if (code == null) return;
    final saved = await showRecoveryCode(
      context,
      code,
      isNew: s.codeIsNew,
      helper: context.l10n.cloudRecordingKeysCodeHelper,
    );
    await (saved ? cubit.codeSaved() : Future<void>.sync(cubit.codeDismissed));
  }

  void _effect(BuildContext context, ClipKeysState s) {
    final l = context.l10n;
    void ok(String text) =>
        CsToast.show(context, text, kind: CsToastKind.success);
    void no(String text) =>
        CsToast.show(context, text, kind: CsToastKind.error);
    switch (s.effect) {
      case ClipKeysEffect.showCode:
        unawaited(_showCode(context, s));
      case ClipKeysEffect.askCode:
        unawaited(askRecoveryCode(context));
      case ClipKeysEffect.enabled:
        ok(l.cloudRecordingKeysOn);
      case ClipKeysEffect.disabled:
        CsToast.show(context, l.cloudRecordingKeysOff);
      case ClipKeysEffect.rotated:
        ok(l.cloudRecordingKeysRotated);
      case ClipKeysEffect.imported:
        ok(l.cloudRecordingKeysImported(s.added));
        onKeys?.call();
      case ClipKeysEffect.nothingNew:
        CsToast.show(context, l.cloudRecordingKeysNothingNew);
      case ClipKeysEffect.restored:
        ok(l.cloudRecordingKeysRestored);
        onKeys?.call();
      case ClipKeysEffect.wrongCode:
        no(l.cloudRecordingKeysWrongCode);
      case ClipKeysEffect.badFile:
        no(l.cloudRecordingKeysBadFile);
      case ClipKeysEffect.noCopy:
        CsToast.show(
          context,
          l.cloudRecordingKeysNoCopy,
          kind: CsToastKind.warning,
        );
      case ClipKeysEffect.needsSignIn:
        unawaited(context.push(AccountPaths.account));
      case ClipKeysEffect.failed:
        showFailure(context, s.effectFailure);
      case null:
        break;
    }
  }

  @override
  Widget build(BuildContext context) =>
      BlocListener<ClipKeysCubit, ClipKeysState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: _effect,
        child: child,
      );
}

/// Asks for the account's recovery code: it opens the cloud's copy of the
/// keys.
Future<void> askRecoveryCode(BuildContext context) async {
  final cubit = context.read<ClipKeysCubit>();
  final l = context.l10n;
  final text = await showCsTextSheet(
    context,
    title: l.cloudRecordingKeysCodeTitle,
    label: l.homesCodeLabel,
    actionLabel: l.cloudRecordingKeysCodeAction,
    capitalization: TextCapitalization.characters,
    fieldKey: const Key('clipKeys.codeField'),
    actionKey: const Key('clipKeys.codeGo'),
  );
  if (text == null) {
    cubit.codeDismissed();
  } else {
    await cubit.codeEntered(text);
  }
}

/// "Import key file": a file, or its text pasted.
Future<void> importKeys(BuildContext context) async {
  final cubit = context.read<ClipKeysCubit>();
  final picker = GetIt.I.isRegistered<KeyFilePicker>()
      ? GetIt.I<KeyFilePicker>()
      : const SystemKeyFilePicker();
  final text = await showCsSheet<String>(
    context,
    title: context.l10n.cloudRecordingKeysImport,
    scrollable: true,
    builder: (_) => ImportKeysView(picker: picker),
  );
  await cubit.import(text);
}

/// "Save key file", after saying what the file can do.
Future<void> saveKeyFile(BuildContext context) async {
  final cubit = context.read<ClipKeysCubit>();
  final l = context.l10n;
  final yes = await showCsConfirm(
    context,
    title: l.cloudRecordingKeysSaveTitle,
    helper: l.cloudRecordingKeysAnyone,
    confirmLabel: l.cloudRecordingKeysSaveAction,
    cancelLabel: l.commonCancel,
    destructive: false,
    confirmKey: const Key('clipKeys.saveConfirm'),
  );
  if (yes) await cubit.saveKeyFile();
}

/// "New key", once confirmed.
Future<void> newKey(BuildContext context) async {
  final cubit = context.read<ClipKeysCubit>();
  final l = context.l10n;
  final yes = await showCsConfirm(
    context,
    title: l.cloudRecordingKeysRotateTitle,
    helper: l.cloudRecordingKeysRotateHelper,
    confirmLabel: l.cloudRecordingKeysRotate,
    cancelLabel: l.commonCancel,
    destructive: false,
    confirmKey: const Key('clipKeys.rotateConfirm'),
  );
  if (yes) await cubit.rotate();
}

/// Settings → Cloud recording → Your key (Phone only, ADR 0035): the
/// switch, and while it's on the key file and rotation. Under a
/// [ClipKeysCubit] (and [ClipKeysEffects] above it).
class ClipKeysSection extends StatelessWidget {
  const ClipKeysSection({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<ClipKeysCubit>();
    return BlocBuilder<ClipKeysCubit, ClipKeysState>(
      builder: (context, s) {
        if (!s.available || (!s.loading && !s.signedIn)) {
          return const SizedBox.shrink();
        }
        final idle = s.busy == null && !s.loading;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            CsSectionHeader(title: l.cloudRecordingKeysTitle),
            CsGroup(
              key: const Key('clipKeys.group'),
              children: [
                CsSwitchRow(
                  key: const Key('clipKeys.on'),
                  icon: CsIconsFill.lockKey,
                  title: l.cloudRecordingKeysEncrypt,
                  subtitle: l.cloudRecordingKeysEncryptHelper,
                  value: s.on,
                  // Unknown while the cloud doesn't answer.
                  onChanged: idle && (s.on || s.failure == null)
                      ? (on) => unawaited(cubit.setEnabled(on: on))
                      : null,
                ),
                if (s.canRestore)
                  CsRow(
                    key: const Key('clipKeys.restore'),
                    icon: CsIconsFill.password,
                    title: l.cloudRecordingKeysRestore,
                    subtitle: l.cloudRecordingKeysRestoreHelper,
                    onTap: idle ? () => unawaited(cubit.restore()) : null,
                  ),
                if (s.on) ...[
                  if (s.ring != null)
                    CsRow(
                      key: const Key('clipKeys.save'),
                      icon: CsIconsFill.fileArrowDown,
                      title: l.cloudRecordingKeysSave,
                      onTap: () => unawaited(saveKeyFile(context)),
                    ),
                  CsRow(
                    key: const Key('clipKeys.rotate'),
                    icon: CsIconsFill.key,
                    title: l.cloudRecordingKeysRotate,
                    onTap: idle ? () => unawaited(newKey(context)) : null,
                  ),
                  CsRow(
                    key: const Key('clipKeys.import'),
                    icon: CsIconsFill.fileArrowUp,
                    title: l.cloudRecordingKeysImport,
                    onTap: idle ? () => unawaited(importKeys(context)) : null,
                  ),
                ],
              ],
            ),
            if (s.on) ...[
              const SizedBox(height: CsSpace.s8),
              Row(
                key: const Key('clipKeys.anyone'),
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(CsIconsFill.warning, size: 16, color: t.colors.warning),
                  const SizedBox(width: CsSpace.s4),
                  Expanded(
                    child: Text(
                      l.cloudRecordingKeysAnyone,
                      style: t.text.caption.copyWith(color: t.colors.inkMuted),
                    ),
                  ),
                ],
              ),
            ],
            if (s.failure case final f?) ...[
              const SizedBox(height: CsSpace.s8),
              CsFootnote(failureText(l, f)),
            ],
          ],
        );
      },
    );
  }
}

/// The import sheet: choose the saved file, or paste its text.
class ImportKeysView extends StatefulWidget {
  const ImportKeysView({required this.picker, super.key});

  final KeyFilePicker picker;

  @override
  State<ImportKeysView> createState() => _ImportKeysViewState();
}

class _ImportKeysViewState extends State<ImportKeysView> {
  final _text = TextEditingController();

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  Future<void> _choose() async {
    final text = await widget.picker.pickText();
    if (text != null && mounted) Navigator.of(context).pop(text);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          l.cloudRecordingKeysImportHelper,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton.secondary(
          key: const Key('clipKeys.importChoose'),
          label: l.cloudRecordingKeysChoose,
          icon: CsIconsFill.fileText,
          onPressed: () => unawaited(_choose()),
        ),
        const SizedBox(height: CsSpace.s16),
        TextField(
          key: const Key('clipKeys.importField'),
          controller: _text,
          minLines: 3,
          maxLines: 5,
          keyboardType: TextInputType.multiline,
          autocorrect: false,
          enableSuggestions: false,
          enableIMEPersonalizedLearning: false,
          decoration: InputDecoration(
            labelText: l.cloudRecordingKeysImportField,
            alignLabelWithHint: true,
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('clipKeys.importGo'),
          label: l.cloudRecordingKeysImportAction,
          onPressed: () => Navigator.of(context).pop(_text.text),
        ),
      ],
    );
  }
}

/// A cloud clip sealed with a key this phone doesn't have (`409
/// needs_key`): what brings it, the recovery code or a key file. Under a
/// [ClipKeysCubit].
class NeedsKeyCard extends StatelessWidget {
  const NeedsKeyCard({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('cloudClips.needsKey'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(CsIconsFill.lockKey, size: 20, color: t.colors.warning),
              const SizedBox(width: CsSpace.s8),
              Expanded(
                child: Text(
                  l.cloudRecordingNeedsKeyTitle,
                  style: t.text.headline,
                ),
              ),
            ],
          ),
          const SizedBox(height: CsSpace.s4),
          Text(
            l.cloudRecordingNeedsKeyHelper,
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
          const SizedBox(height: CsSpace.s12),
          Wrap(
            spacing: CsSpace.s8,
            runSpacing: CsSpace.s8,
            children: [
              CsButton(
                key: const Key('cloudClips.useCode'),
                label: l.cloudRecordingNeedsKeyCode,
                icon: CsIconsFill.password,
                size: CsButtonSize.compact,
                expand: false,
                onPressed: () =>
                    unawaited(context.read<ClipKeysCubit>().restore()),
              ),
              CsButton.secondary(
                key: const Key('cloudClips.keyFile'),
                label: l.cloudRecordingNeedsKeyFile,
                icon: CsIconsFill.fileArrowUp,
                size: CsButtonSize.compact,
                expand: false,
                onPressed: () => unawaited(importKeys(context)),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
