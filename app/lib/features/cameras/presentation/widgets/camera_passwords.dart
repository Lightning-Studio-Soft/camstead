import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_passwords_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// On the cameras (owners and admins): the hub can't sign in to [count]
/// cameras, their passwords lost with the phone's key (ADR 0044) or changed
/// on the cameras. A tap opens [showCameraPasswords].
class CameraPasswordsBanner extends StatelessWidget {
  const CameraPasswordsBanner({
    required this.count,
    required this.onTap,
    super.key,
  });

  final int count;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('cameras.passwordsNeeded'),
      flat: true,
      onTap: onTap,
      semanticsLabel: l.cameraPasswordsNeeded(count),
      padding: const EdgeInsets.symmetric(
        horizontal: CsSpace.s16,
        vertical: CsSpace.s12,
      ),
      child: Row(
        children: [
          Icon(CsIconsFill.lockKey, color: t.colors.warning),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(l.cameraPasswordsNeeded(count), style: t.text.label),
                Text(
                  l.cameraPasswordsNeededHelper(count),
                  style: t.text.caption,
                ),
              ],
            ),
          ),
          Icon(CsIcons.caretRight, color: t.colors.inkMuted),
        ],
      ),
    );
  }
}

/// One line a camera: its password, given again. [cubit] is closed when the
/// sheet goes.
Future<void> showCameraPasswords(
  BuildContext context,
  CameraPasswordsCubit cubit,
) async {
  await showCsSheet<void>(
    context,
    title: context.l10n.cameraPasswordsTitle,
    scrollable: true,
    builder: (ctx) => BlocProvider.value(
      value: cubit,
      child: CameraPasswordsList(onDone: () => Navigator.of(ctx).pop()),
    ),
  );
  await cubit.close();
}

/// The lines of [showCameraPasswords].
class CameraPasswordsList extends StatefulWidget {
  const CameraPasswordsList({required this.onDone, super.key});

  final VoidCallback onDone;

  @override
  State<CameraPasswordsList> createState() => _CameraPasswordsListState();
}

class _CameraPasswordsListState extends State<CameraPasswordsList> {
  final _fields = <String, TextEditingController>{};

  TextEditingController _field(String id) =>
      _fields.putIfAbsent(id, TextEditingController.new);

  @override
  void dispose() {
    for (final f in _fields.values) {
      f.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return BlocBuilder<CameraPasswordsCubit, CameraPasswordsState>(
      builder: (context, s) {
        final cubit = context.read<CameraPasswordsCubit>();
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(l.cameraPasswordsHelper, style: t.text.caption),
            const SizedBox(height: CsSpace.s16),
            for (final row in s.rows)
              Padding(
                padding: const EdgeInsets.only(bottom: CsSpace.s12),
                child: _Line(
                  row: row,
                  controller: _field(row.camera.id),
                  onSave: (password) =>
                      cubit.save(row.camera.id, password.trim()),
                ),
              ),
            const SizedBox(height: CsSpace.s8),
            CsButton(
              key: const Key('passwords.done'),
              label: l.commonDone,
              variant: s.allSaved
                  ? CsButtonVariant.primary
                  : CsButtonVariant.secondary,
              onPressed: widget.onDone,
            ),
          ],
        );
      },
    );
  }
}

class _Line extends StatelessWidget {
  const _Line({
    required this.row,
    required this.controller,
    required this.onSave,
  });

  final PasswordRow row;
  final TextEditingController controller;
  final ValueChanged<String> onSave;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final id = row.camera.id;
    final saved = row.status == PasswordRowStatus.saved;
    final failure = row.status == PasswordRowStatus.failed ? row.failure : null;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(
          child: TextField(
            key: Key('passwords.field.$id'),
            controller: controller,
            enabled: !saved,
            obscureText: true,
            autocorrect: false,
            enableSuggestions: false,
            textInputAction: TextInputAction.done,
            onSubmitted: onSave,
            decoration: InputDecoration(
              labelText: row.camera.name,
              // A Tapo camera's login is the TP-Link password (ADR 0059).
              helperText: row.camera.takesCloudPassword
                  ? l.brandPresetsCloudPassword
                  : null,
              errorText: failure == null ? null : failureText(l, failure),
              errorMaxLines: 2,
            ),
          ),
        ),
        const SizedBox(width: CsSpace.s12),
        Padding(
          // Level with the field's text.
          padding: const EdgeInsets.only(top: CsSpace.s8),
          child: AnimatedSwitcher(
            duration: CsMotion.of(context, CsMotion.fast),
            child: saved
                ? Row(
                    key: Key('passwords.saved.$id'),
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      // As tall as the compact button it replaces.
                      const SizedBox(height: CsSpace.s40),
                      Icon(CsIconsBold.checkCircle, color: t.colors.success),
                      const SizedBox(width: CsSpace.s4),
                      Text(
                        l.cameraPasswordsSaved,
                        style: t.text.label.copyWith(color: t.colors.success),
                      ),
                    ],
                  )
                : CsButton.secondary(
                    key: Key('passwords.save.$id'),
                    label: l.commonSave,
                    size: CsButtonSize.compact,
                    expand: false,
                    loading: row.status == PasswordRowStatus.saving,
                    onPressed: () => onSave(controller.text),
                  ),
          ),
        ),
      ],
    );
  }
}
