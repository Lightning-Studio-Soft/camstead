import 'package:camstead/core/design/cs_button.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Section title with an optional trailing action ("See all").
class CsSectionHeader extends StatelessWidget {
  const CsSectionHeader({
    required this.title,
    this.actionLabel,
    this.onAction,
    this.actionKey,
    this.padding = const EdgeInsets.only(top: CsSpace.s16, bottom: CsSpace.s8),
    super.key,
  });

  final String title;
  final String? actionLabel;
  final VoidCallback? onAction;
  final Key? actionKey;
  final EdgeInsetsGeometry padding;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final title = Semantics(
      header: true,
      child: Text(this.title, style: t.text.headline),
    );
    final action = actionLabel != null && onAction != null
        ? CsButton.ghost(
            key: actionKey,
            label: actionLabel!,
            onPressed: onAction,
          )
        : null;
    // The action goes under the title only when both don't fit on one line
    // (large text, a long title): never "Cloud recordin / g", and never
    // stacked under a short title that fits.
    return Padding(
      padding: padding,
      child: LayoutBuilder(
        builder: (context, box) {
          final stacked =
              action != null && !_fits(context, box.maxWidth, t.text.headline);
          return stacked
              ? Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [title, action],
                )
              : Row(
                  children: [
                    Expanded(child: title),
                    ?action,
                  ],
                );
        },
      ),
    );
  }

  /// The title on one line and the action beside it, at this text size.
  bool _fits(BuildContext context, double width, TextStyle style) {
    if (!width.isFinite) return true;
    final scaler = MediaQuery.textScalerOf(context);
    double measure(String text, TextStyle s) {
      final p = TextPainter(
        text: TextSpan(text: text, style: s),
        textDirection: Directionality.of(context),
        textScaler: scaler,
        maxLines: 1,
      )..layout();
      final w = p.width;
      p.dispose();
      return w;
    }

    final t = context.cs;
    // A ghost button: its label plus its padding.
    final actionWidth =
        measure(actionLabel!, t.text.label) + CsSpace.s16 * 2 + CsSpace.s8;
    return measure(title, style) + actionWidth <= width;
  }
}
