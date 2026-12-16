import 'package:camstead/core/design/cs_badges.dart';
import 'package:camstead/core/design/cs_button.dart';
import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// What an empty screen means.
enum CsEmptyKind {
  /// A real empty moment (no cameras yet, all quiet, nobody invited): warm,
  /// the icon in a tinted circle that pops in, one clear button.
  empty,

  /// An error, "not supported" or "owner only": calm and plain, a muted
  /// icon and no colour.
  problem,
}

/// Icon + ≤ 5-word line (+ ≤ 1-line helper) + one button. Never a paragraph.
/// [CsEmptyState.new] is a problem (calm); [CsEmptyState.empty] a real empty
/// moment (warm). No drawn art: the icons only.
class CsEmptyState extends StatelessWidget {
  const CsEmptyState({
    required this.title,
    this.helper,
    this.icon,
    this.actionLabel,
    this.onAction,
    this.actionKey,
    super.key,
  }) : kind = CsEmptyKind.problem;

  /// A real empty moment: warm, with one clear button.
  const CsEmptyState.empty({
    required this.title,
    this.helper,
    this.icon,
    this.actionLabel,
    this.onAction,
    this.actionKey,
    super.key,
  }) : kind = CsEmptyKind.empty;

  final CsEmptyKind kind;
  final String title;
  final String? helper;
  final IconData? icon;
  final String? actionLabel;
  final VoidCallback? onAction;
  final Key? actionKey;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final warm = kind == CsEmptyKind.empty;
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(CsSpace.s24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            ExcludeSemantics(
              child: warm
                  ? CsPop(
                      from: 0.8,
                      child: Container(
                        width: 112,
                        height: 112,
                        decoration: BoxDecoration(
                          color: t.colors.primaryContainer,
                          shape: BoxShape.circle,
                        ),
                        child: Icon(
                          icon ?? CsIconsFill.sparkle,
                          size: 48,
                          color: t.colors.onPrimaryContainer,
                        ),
                      ),
                    )
                  : Icon(
                      icon ?? CsIcons.info,
                      size: 40,
                      color: t.colors.inkMuted,
                    ),
            ),
            SizedBox(height: warm ? CsSpace.s20 : CsSpace.s12),
            Text(
              title,
              style: warm
                  ? t.text.headline
                  : t.text.label.copyWith(color: t.colors.ink),
              textAlign: TextAlign.center,
            ),
            if (helper != null) ...[
              const SizedBox(height: CsSpace.s6),
              Text(
                helper!,
                style: (warm ? t.text.body : t.text.caption).copyWith(
                  color: t.colors.inkMuted,
                ),
                textAlign: TextAlign.center,
              ),
            ],
            if (actionLabel != null && onAction != null) ...[
              SizedBox(height: warm ? CsSpace.s20 : CsSpace.s16),
              if (warm)
                CsButton(
                  key: actionKey,
                  label: actionLabel!,
                  onPressed: onAction,
                  expand: false,
                )
              else
                CsButton.secondary(
                  key: actionKey,
                  label: actionLabel!,
                  onPressed: onAction,
                  expand: false,
                ),
            ],
          ],
        ),
      ),
    );
  }
}
