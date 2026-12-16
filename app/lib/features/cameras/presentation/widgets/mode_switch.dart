import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:flutter/material.dart';

/// Home / Away as two big cards (2026-12-04): "I'm home · Alerts
/// off" and "I'm away · Alerts on". The chosen one fills with the primary
/// colour and its icon turns filled; at large text they stack.
class ModeSwitch extends StatelessWidget {
  const ModeSwitch({
    required this.mode,
    required this.onChanged,
    required this.homeLabel,
    required this.awayLabel,
    required this.homeHelper,
    required this.awayHelper,
    super.key,
  });

  /// Null while unknown (both cards wait, dimmed).
  final HubMode? mode;
  final ValueChanged<HubMode>? onChanged;
  final String homeLabel;
  final String awayLabel;
  final String homeHelper;
  final String awayHelper;

  @override
  Widget build(BuildContext context) {
    final away = mode == HubMode.away;
    final home = _ModeCard(
      key: const Key('mode.home'),
      label: homeLabel,
      helper: homeHelper,
      icon: CsIcons.house,
      activeIcon: CsIconsFill.house,
      active: mode != null && !away,
      onTap: onChanged == null ? null : () => onChanged!(HubMode.home),
    );
    final awayCard = _ModeCard(
      key: const Key('mode.away'),
      label: awayLabel,
      helper: awayHelper,
      icon: CsIcons.shield,
      activeIcon: CsIconsFill.shieldCheck,
      active: away,
      onTap: onChanged == null ? null : () => onChanged!(HubMode.away),
    );
    // Large text: one above the other, so neither word breaks.
    final stacked = MediaQuery.textScalerOf(context).scale(16) / 16 > 1.5;
    return Opacity(
      opacity: mode == null ? 0.6 : 1,
      child: stacked
          ? Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                home,
                const SizedBox(height: CsSpace.s12),
                awayCard,
              ],
            )
          : IntrinsicHeight(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(child: home),
                  const SizedBox(width: CsSpace.s12),
                  Expanded(child: awayCard),
                ],
              ),
            ),
    );
  }
}

class _ModeCard extends StatelessWidget {
  const _ModeCard({
    required this.label,
    required this.helper,
    required this.icon,
    required this.activeIcon,
    required this.active,
    required this.onTap,
    super.key,
  });

  final String label;
  final String helper;
  final IconData icon;
  final IconData activeIcon;
  final bool active;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final fg = active ? c.onPrimary : c.ink;
    final muted = active ? c.onPrimary : c.inkMuted;
    final d = CsMotion.of(context, CsMotion.base);
    return Semantics(
      button: true,
      selected: active,
      label: '$label, $helper',
      child: ExcludeSemantics(
        child: CsPressable(
          onTap: active || onTap == null
              ? null
              : () {
                  CsHaptics.medium();
                  onTap!();
                },
          pressedScale: 0.97,
          child: AnimatedContainer(
            duration: d,
            curve: CsMotion.baseCurve,
            constraints: const BoxConstraints(minHeight: 88),
            padding: const EdgeInsets.all(CsSpace.s16),
            decoration: BoxDecoration(
              color: active ? c.primary : c.surfaceRaised,
              borderRadius: t.radii.cardBr,
              border: active ? null : Border.all(color: c.line),
              boxShadow: active
                  ? [
                      BoxShadow(
                        color: c.primary.withValues(alpha: 0.35),
                        blurRadius: 14,
                        offset: const Offset(0, 4),
                      ),
                    ]
                  : t.shadowSoft,
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                AnimatedSwitcher(
                  duration: d,
                  transitionBuilder: (child, a) => RotationTransition(
                    turns: Tween<double>(begin: -0.12, end: 0).animate(a),
                    child: ScaleTransition(scale: a, child: child),
                  ),
                  child: Icon(
                    active ? activeIcon : icon,
                    key: ValueKey(active),
                    size: 28,
                    color: active ? c.onPrimary : c.primary,
                  ),
                ),
                const SizedBox(height: CsSpace.s8),
                Text(label, style: t.text.headline.copyWith(color: fg)),
                Text(helper, style: t.text.caption.copyWith(color: muted)),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The header's background: the theme's hero wash at Home, a deeper tint
/// when Away, and a soft ripple spreading from the switch on each change.
class ModeWash extends StatefulWidget {
  const ModeWash({required this.mode, required this.child, super.key});
  final HubMode? mode;
  final Widget child;

  @override
  State<ModeWash> createState() => _ModeWashState();
}

class _ModeWashState extends State<ModeWash>
    with SingleTickerProviderStateMixin {
  late final AnimationController _ripple = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 900),
  );

  @override
  void didUpdateWidget(ModeWash old) {
    super.didUpdateWidget(old);
    if (old.mode != null && widget.mode != null && old.mode != widget.mode) {
      if (!CsMotion.reduce(context)) _ripple.forward(from: 0);
    }
  }

  @override
  void dispose() {
    _ripple.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final away = widget.mode == HubMode.away;
    final gradient = away
        ? LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [Color.lerp(c.primaryContainer, c.primary, 0.22)!, c.bg],
          )
        : t.hero;
    // Beside an iPhone Duo's camera it goes on under the strip.
    return SideStripWash(
      background: AnimatedContainer(
        duration: CsMotion.of(context, const Duration(milliseconds: 600)),
        curve: CsMotion.baseCurve,
        decoration: BoxDecoration(gradient: gradient),
        child: AnimatedBuilder(
          animation: _ripple,
          builder: (context, _) => CustomPaint(
            painter: _RipplePainter(
              t: _ripple.value,
              color: c.primary,
              origin: Alignment(away ? 0.5 : -0.5, 0.55),
            ),
          ),
        ),
      ),
      child: widget.child,
    );
  }
}

class _RipplePainter extends CustomPainter {
  _RipplePainter({required this.t, required this.color, required this.origin});
  final double t;
  final Color color;
  final Alignment origin;

  @override
  void paint(Canvas canvas, Size size) {
    if (t == 0 || t == 1) return;
    final center = origin.alongSize(size);
    final maxR = size.longestSide * 1.1;
    final k = Curves.easeOutCubic.transform(t);
    canvas.drawCircle(
      center,
      maxR * k,
      Paint()..color = color.withValues(alpha: 0.16 * (1 - t)),
    );
  }

  @override
  bool shouldRepaint(_RipplePainter old) => old.t != t || old.origin != origin;
}
