import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/contrast_math.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Debug-only: every bundled theme with the contrast ratio of each rule
/// (`contrastRules`), failures in red.
class ThemeDebugScreen extends StatelessWidget {
  const ThemeDebugScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final themes = context.watch<ThemeCubit>().state.available;
    return Scaffold(
      appBar: CsAppBar(title: Text(context.l10n.devThemes)),
      body: ListView.builder(
        padding: CsLayout.inset(context, const EdgeInsets.all(CsSpace.screen)),
        itemCount: themes.length,
        itemBuilder: (context, i) => Padding(
          padding: const EdgeInsets.only(bottom: CsSpace.s16),
          child: _ThemeCard(spec: themes[i], tokens: t),
        ),
      ),
    );
  }
}

class _ThemeCard extends StatelessWidget {
  const _ThemeCard({required this.spec, required this.tokens});
  final ThemeSpec spec;
  final CsTokens tokens;

  @override
  Widget build(BuildContext context) {
    final argb = spec.colors.toArgb();
    final t = tokens;
    return CsCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              for (final role in [
                'bg',
                'surfaceRaised',
                'primary',
                'ink',
                'live',
              ])
                Container(
                  width: 20,
                  height: 20,
                  margin: const EdgeInsets.only(right: CsSpace.s4),
                  decoration: BoxDecoration(
                    color: spec.colors.roles[role],
                    shape: BoxShape.circle,
                    border: Border.all(color: t.colors.line),
                  ),
                ),
              const SizedBox(width: CsSpace.s8),
              Expanded(child: Text(spec.name, style: t.text.headline)),
            ],
          ),
          const SizedBox(height: CsSpace.s8),
          Wrap(
            spacing: CsSpace.s12,
            runSpacing: CsSpace.s4,
            children: [
              for (final r in contrastRules)
                Text(
                  '${r.fg}/${r.bg} ${contrastOf(argb[r.fg]!, argb[r.bg]!).toStringAsFixed(1)}',
                  style: t.text.caption.copyWith(
                    color: contrastOf(argb[r.fg]!, argb[r.bg]!) >= r.min
                        ? t.colors.inkMuted
                        : t.colors.danger,
                  ),
                ),
            ],
          ),
        ],
      ),
    );
  }
}
