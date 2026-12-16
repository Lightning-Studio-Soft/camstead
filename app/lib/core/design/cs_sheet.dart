import 'package:camstead/core/design/cs_button.dart';
import 'package:camstead/core/design/cs_layout.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Modal bottom sheet with the design-system shape, handle and padding.
Future<T?> showCsSheet<T>(
  BuildContext context, {
  required WidgetBuilder builder,
  String? title,
  bool scrollable = false,
}) => showModalBottomSheet<T>(
  context: context,
  isScrollControlled: true,
  useSafeArea: true,
  constraints: const BoxConstraints(maxWidth: 640),
  sheetAnimationStyle: AnimationStyle(
    duration: CsMotion.of(context, CsMotion.slow),
    reverseDuration: CsMotion.of(context, CsMotion.base),
  ),
  builder: (ctx) {
    final sheet = CsSheet(
      title: title,
      scrollable: scrollable,
      child: builder(ctx),
    );
    final height = MediaQuery.sizeOf(ctx).height;
    if (!scrollable || height >= CsLayout.compactHeight) return sheet;
    // On a phone on its side a long sheet would fill the display: nothing
    // beside it to tap, and pulling its handle brings the system's
    // notifications down instead.
    return ConstrainedBox(
      constraints: BoxConstraints(
        maxHeight: height - 2 * kMinInteractiveDimension,
      ),
      child: sheet,
    );
  },
);

class CsSheet extends StatelessWidget {
  const CsSheet({
    required this.child,
    this.title,
    this.scrollable = false,
    super.key,
  });

  final Widget child;
  final String? title;
  final bool scrollable;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final body = Padding(
      padding: EdgeInsetsDirectional.fromSTEB(
        CsSpace.screen,
        0,
        CsSpace.screen,
        CsSpace.s24 + MediaQuery.viewInsetsOf(context).bottom,
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (title != null) ...[
            Semantics(header: true, child: Text(title!, style: t.text.title)),
            const SizedBox(height: CsSpace.s16),
          ],
          child,
        ],
      ),
    );
    return scrollable ? SingleChildScrollView(child: body) : body;
  }
}

/// A yes/no sheet ("Remove camera?"). Resolves true on confirm.
Future<bool> showCsConfirm(
  BuildContext context, {
  required String title,
  required String confirmLabel,
  required String cancelLabel,
  String? helper,
  bool destructive = true,
  Key? confirmKey,
}) async {
  final ok = await showCsSheet<bool>(
    context,
    title: title,
    builder: (_) => CsConfirmBody(
      helper: helper,
      confirmLabel: confirmLabel,
      cancelLabel: cancelLabel,
      destructive: destructive,
      confirmKey: confirmKey,
    ),
  );
  return ok ?? false;
}

/// What [showCsConfirm] shows under its title: the helper, then confirm and
/// cancel, which close the sheet with true or false.
class CsConfirmBody extends StatelessWidget {
  const CsConfirmBody({
    required this.confirmLabel,
    required this.cancelLabel,
    this.helper,
    this.destructive = true,
    this.confirmKey,
    super.key,
  });

  final String confirmLabel;
  final String cancelLabel;
  final String? helper;
  final bool destructive;
  final Key? confirmKey;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    mainAxisSize: MainAxisSize.min,
    children: [
      if (helper case final h?) ...[
        Text(
          h,
          style: context.cs.text.body.copyWith(
            color: context.cs.colors.inkMuted,
          ),
        ),
        const SizedBox(height: CsSpace.s20),
      ],
      CsButton(
        key: confirmKey,
        label: confirmLabel,
        variant: destructive
            ? CsButtonVariant.destructive
            : CsButtonVariant.primary,
        onPressed: () => Navigator.of(context).pop(true),
      ),
      const SizedBox(height: CsSpace.s8),
      CsButton.ghost(
        label: cancelLabel,
        expand: true,
        size: CsButtonSize.large,
        onPressed: () => Navigator.of(context).pop(false),
      ),
    ],
  );
}

/// A one-field sheet ("Rename"). Resolves to the text, or null.
Future<String?> showCsTextSheet(
  BuildContext context, {
  required String title,
  required String label,
  required String actionLabel,
  String initial = '',
  int? maxLength,
  TextCapitalization capitalization = TextCapitalization.words,
  TextInputType? keyboardType,
  bool obscure = false,
  Key? fieldKey,
  Key? actionKey,
}) => showCsSheet<String>(
  context,
  title: title,
  builder: (_) => CsTextForm(
    label: label,
    actionLabel: actionLabel,
    initial: initial,
    maxLength: maxLength,
    capitalization: capitalization,
    keyboardType: keyboardType,
    obscure: obscure,
    fieldKey: fieldKey,
    actionKey: actionKey,
  ),
);

/// What [showCsTextSheet] shows under its title: one field and its action,
/// which closes the sheet with the text.
class CsTextForm extends StatefulWidget {
  const CsTextForm({
    required this.label,
    required this.actionLabel,
    this.initial = '',
    this.capitalization = TextCapitalization.words,
    this.keyboardType,
    this.maxLength,
    this.obscure = false,
    this.fieldKey,
    this.actionKey,
    super.key,
  });

  final String label;
  final String actionLabel;
  final String initial;
  final int? maxLength;
  final TextCapitalization capitalization;
  final TextInputType? keyboardType;

  /// Secrets: hidden, no suggestions.
  final bool obscure;
  final Key? fieldKey;
  final Key? actionKey;

  @override
  State<CsTextForm> createState() => _CsTextFormState();
}

class _CsTextFormState extends State<CsTextForm> {
  late final _text = TextEditingController(text: widget.initial);

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    mainAxisSize: MainAxisSize.min,
    children: [
      TextField(
        key: widget.fieldKey,
        controller: _text,
        autofocus: true,
        textCapitalization: widget.capitalization,
        keyboardType: widget.keyboardType,
        maxLength: widget.maxLength,
        obscureText: widget.obscure,
        autocorrect: !widget.obscure,
        enableSuggestions: !widget.obscure,
        decoration: InputDecoration(labelText: widget.label),
        onSubmitted: (v) => Navigator.of(context).pop(v),
      ),
      const SizedBox(height: CsSpace.s16),
      CsButton(
        key: widget.actionKey,
        label: widget.actionLabel,
        onPressed: () => Navigator.of(context).pop(_text.text),
      ),
    ],
  );
}
