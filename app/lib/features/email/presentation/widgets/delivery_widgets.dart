import 'dart:async';

import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/email/presentation/cubit/camera_email_cubit.dart';
import 'package:camstead/features/email/presentation/screens/week_editor_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

/// Pieces the email and FTP pages share: labels, choice chips, the week
/// rows, text sheets and what a save or a test said.

/// "30 s", "5 min", "1 h".
String intervalLabel(AppLocalizations l, int seconds) {
  if (seconds < 60) return l.emailSeconds(seconds);
  if (seconds < 3600 || seconds % 3600 != 0) {
    return l.emailMinutes(seconds ~/ 60);
  }
  return l.emailHours(seconds ~/ 3600);
}

String triggerLabel(AppLocalizations l, String trigger) =>
    trigger == Trigger.timer ? l.emailTimer : kindLabel(l, trigger);

IconData triggerIcon(String trigger) =>
    trigger == Trigger.timer ? CsIconsFill.clock : detectionIcon(trigger);

/// "Always", "Never" or "63 h a week".
String weekLabel(AppLocalizations l, AlarmWeek w) {
  if (w.always) return l.emailAlways;
  if (w.never) return l.emailNever;
  return l.emailHoursAWeek(w.count);
}

/// Why a test didn't go, in a line.
String testFailureText(AppLocalizations l, TestOutcome? o) =>
    switch (o?.reason) {
      'unreachable' => l.emailTestUnreachable,
      'login' => l.emailTestLogin,
      'tls' => l.emailTestTls,
      'refused' => l.emailTestRefused,
      _ => l.emailTestFailed,
    };

/// The toasts for a save or a test.
void showDeliveryEffect(
  BuildContext context,
  DeliveryEffect? effect, {
  required AppFailure? failure,
  required TestOutcome? outcome,
  required String testSent,
  String? inUse,
}) {
  final l = context.l10n;
  switch (effect) {
    case DeliveryEffect.saved:
      CsToast.show(context, l.emailSaved, kind: CsToastKind.success);
    case DeliveryEffect.changed:
      CsToast.show(context, l.emailChanged, kind: CsToastKind.warning);
    case DeliveryEffect.testSent:
      CsToast.show(context, testSent, kind: CsToastKind.success);
    case DeliveryEffect.testFailed:
      CsToast.show(
        context,
        testFailureText(l, outcome),
        kind: CsToastKind.error,
      );
    case DeliveryEffect.failed:
      if (failure?.code == 'ftp_in_use' && inUse != null) {
        CsToast.show(context, inUse, kind: CsToastKind.warning);
      } else if (failure?.kind == FailureKind.invalidRequest) {
        CsToast.show(context, l.emailInvalid, kind: CsToastKind.error);
      } else {
        showFailure(context, failure);
      }
    case null:
      break;
  }
}

/// A caption and a chip per choice.
class ChoiceChips<T> extends StatelessWidget {
  const ChoiceChips({
    required this.label,
    required this.choices,
    required this.selected,
    required this.labelOf,
    required this.keyPrefix,
    this.onSelected,
    super.key,
  });

  final String label;
  final List<T> choices;
  final T? selected;
  final String Function(T) labelOf;
  final String keyPrefix;
  final ValueChanged<T>? onSelected;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: t.text.caption),
        const SizedBox(height: CsSpace.s8),
        Wrap(
          spacing: CsSpace.s8,
          runSpacing: CsSpace.s8,
          children: [
            for (final c in choices)
              CsChip(
                key: Key('$keyPrefix.$c'),
                label: labelOf(c),
                selected: c == selected,
                onTap: onSelected == null ? null : () => onSelected!(c),
              ),
          ],
        ),
      ],
    );
  }
}

/// A text sheet for one field; null when dismissed.
Future<String?> editText(
  BuildContext context, {
  required String title,
  required String initial,
  required Key fieldKey,
  bool obscure = false,
  TextInputType keyboard = TextInputType.text,
  int maxLength = 127,
}) => showCsTextSheet(
  context,
  title: title,
  label: title,
  actionLabel: context.l10n.commonDone,
  initial: initial,
  maxLength: maxLength,
  capitalization: TextCapitalization.none,
  keyboardType: keyboard,
  obscure: obscure,
  fieldKey: fieldKey,
  actionKey: const Key('delivery.fieldDone'),
);

/// A port, 1–65535; null when dismissed or not a port.
Future<int?> editPort(
  BuildContext context, {
  required int initial,
  required Key fieldKey,
}) async {
  final v = await editText(
    context,
    title: context.l10n.emailPort,
    initial: '$initial',
    fieldKey: fieldKey,
    keyboard: TextInputType.number,
    maxLength: 5,
  );
  final n = int.tryParse(v ?? '');
  return n != null && n >= 1 && n <= 65535 ? n : null;
}

/// One row per week of the schedule; a tap opens the week editor at
/// [pathOf] and hands its hours to [onChanged].
class WeekRows extends StatelessWidget {
  const WeekRows({
    required this.weeks,
    required this.pathOf,
    required this.keyPrefix,
    required this.editable,
    this.busy = false,
    this.onChanged,
    super.key,
  });

  final List<AlarmWeek> weeks;
  final String Function(String trigger) pathOf;
  final String keyPrefix;

  /// The owner: the week opens to edit (else to read).
  final bool editable;

  /// Saving or testing: the weeks wait (an owner never sees them read only).
  final bool busy;
  final ValueChanged<AlarmWeek>? onChanged;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        for (final w in weeks)
          CsRow(
            key: Key('$keyPrefix.${w.trigger}'),
            icon: triggerIcon(w.trigger),
            title: triggerLabel(l, w.trigger),
            value: weekLabel(l, w),
            onTap: busy
                ? null
                : () async {
                    final hours = await context.push<String>(
                      pathOf(w.trigger),
                      extra: WeekEditorArgs(
                        title: triggerLabel(l, w.trigger),
                        week: w,
                        editable: editable,
                      ),
                    );
                    if (hours != null) onChanged?.call(w.withHours(hours));
                  },
          ),
      ],
    );
  }
}

/// Save and Send test under a form: the test checks what's saved.
class SaveAndTest extends StatelessWidget {
  const SaveAndTest({
    required this.dirty,
    required this.saving,
    required this.testing,
    required this.onSave,
    required this.onTest,
    required this.keyPrefix,
    super.key,
  });

  final bool dirty;
  final bool saving;
  final bool testing;
  final VoidCallback? onSave;
  final VoidCallback? onTest;
  final String keyPrefix;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsButton(
          key: Key('$keyPrefix.save'),
          label: l.commonSave,
          loading: saving,
          onPressed: dirty && !saving && !testing ? onSave : null,
        ),
        const SizedBox(height: CsSpace.s12),
        CsButton.secondary(
          key: Key('$keyPrefix.test'),
          label: l.emailTest,
          icon: CsIcons.paperPlaneTilt,
          loading: testing,
          onPressed: !dirty && !saving && !testing ? onTest : null,
        ),
        if (dirty && onTest != null) ...[
          const SizedBox(height: CsSpace.s8),
          Text(
            l.emailSaveToTest,
            key: Key('$keyPrefix.saveToTest'),
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
            textAlign: TextAlign.center,
          ),
        ],
      ],
    );
  }
}

/// Leaving with unsaved changes asks first.
class UnsavedGuard extends StatelessWidget {
  const UnsavedGuard({
    required this.dirty,
    required this.onDiscard,
    required this.child,
    super.key,
  });

  final bool dirty;
  final VoidCallback onDiscard;
  final Widget child;

  Future<void> _leave(BuildContext context) async {
    final l = context.l10n;
    final discard = await showCsConfirm(
      context,
      title: l.emailUnsaved,
      confirmLabel: l.emailDiscard,
      cancelLabel: l.emailKeepEditing,
      confirmKey: const Key('delivery.discard'),
    );
    if (discard && context.mounted) {
      onDiscard();
      context.pop();
    }
  }

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: !dirty,
    onPopInvokedWithResult: (didPop, _) {
      if (!didPop) unawaited(_leave(context));
    },
    child: child,
  );
}
