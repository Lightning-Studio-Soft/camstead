import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/platform/system_settings.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:mobile_scanner/mobile_scanner.dart';

/// Builds the camera preview that reads QR codes. Registered in DI so tests
/// (and devices without a camera) can swap it.
typedef ScannerBuilder = Widget Function(
  BuildContext context,
  ValueChanged<String> onCode,
);

Widget buildMobileScanner(BuildContext context, ValueChanged<String> onCode) =>
    MobileScannerView(onCode: onCode);

/// mobile_scanner preview, QR codes only.
class MobileScannerView extends StatefulWidget {
  const MobileScannerView({required this.onCode, super.key});
  final ValueChanged<String> onCode;

  @override
  State<MobileScannerView> createState() => _MobileScannerViewState();
}

class _MobileScannerViewState extends State<MobileScannerView>
    with WidgetsBindingObserver {
  final _controller = MobileScannerController(
    formats: const [BarcodeFormat.qrCode],
    detectionSpeed: DetectionSpeed.noDuplicates,
  );

  /// Sent to the phone's settings to allow the camera: try again on the way
  /// back. mobile_scanner doesn't without the permission, and trying on
  /// every return would ask again and again on Android.
  var _allowing = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state != AppLifecycleState.resumed || !_allowing) return;
    _allowing = false;
    unawaited(_controller.start());
  }

  void _allow() {
    _allowing = true;
    unawaited(openSystemSettings(SettingsPage.camera));
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    unawaited(_controller.dispose());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MobileScanner(
    controller: _controller,
    onDetect: (capture) {
      for (final b in capture.barcodes) {
        final raw = b.rawValue;
        if (raw != null && raw.isNotEmpty) {
          widget.onCode(raw);
          return;
        }
      }
    },
    errorBuilder: (context, error) =>
        error.errorCode == MobileScannerErrorCode.permissionDenied
        ? ScannerUnavailable(onAllow: _allow)
        : const ScannerUnavailable(),
    placeholderBuilder: (context) => ColoredBox(color: context.cs.colors.scrim),
  );
}

/// What to do instead when the camera can't scan, on a screen other than
/// pairing (which says to paste the link).
class ScannerFallback extends InheritedWidget {
  const ScannerFallback({
    required this.helper,
    required super.child,
    super.key,
  });

  final String helper;

  static String? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ScannerFallback>()?.helper;

  @override
  bool updateShouldNotify(ScannerFallback oldWidget) =>
      oldWidget.helper != helper;
}

/// What the viewfinder shows when there's no camera (or no permission).
class ScannerUnavailable extends StatelessWidget {
  const ScannerUnavailable({this.onAllow, super.key});

  /// Set when the person refused the app the camera: opens the settings page
  /// that gives it back.
  final VoidCallback? onAllow;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return ColoredBox(
      color: t.colors.scrim,
      child: Center(
        // Inside the frame's corners at any text size (finding 14): it
        // shrinks rather than run over them.
        child: Padding(
          padding: const EdgeInsets.all(CsSpace.s40),
          child: FittedBox(
            fit: BoxFit.scaleDown,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(CsIcons.cameraSlash, size: 40, color: t.colors.onScrim),
                const SizedBox(height: CsSpace.s12),
                Text(
                  onAllow == null
                      ? l.pairingCameraUnavailable
                      : l.pairingCameraOff,
                  style: t.text.headline.copyWith(color: t.colors.onScrim),
                  textAlign: TextAlign.center,
                ),
                // One way out: the page's own buttons are the other.
                if (onAllow != null) ...[
                  const SizedBox(height: CsSpace.s16),
                  CsButton(
                    key: const Key('scanner.settings'),
                    label: l.commonOpenSettings,
                    size: CsButtonSize.compact,
                    expand: false,
                    onPressed: onAllow,
                  ),
                ] else ...[
                  const SizedBox(height: CsSpace.s4),
                  Text(
                    ScannerFallback.of(context) ?? l.pairingCameraHelper,
                    style: t.text.caption.copyWith(
                      color: t.colors.onScrim.withValues(alpha: 0.8),
                    ),
                    textAlign: TextAlign.center,
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The viewfinder frame: rounded window with corner brackets and, while
/// [scanning], a soft line sweeping down. Reduce motion: no sweep.
class Viewfinder extends StatefulWidget {
  const Viewfinder({required this.child, required this.scanning, super.key});
  final Widget child;
  final bool scanning;

  @override
  State<Viewfinder> createState() => _ViewfinderState();
}

class _ViewfinderState extends State<Viewfinder>
    with SingleTickerProviderStateMixin {
  late final AnimationController _sweep = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 2200),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _sync();
  }

  @override
  void didUpdateWidget(Viewfinder old) {
    super.didUpdateWidget(old);
    _sync();
  }

  void _sync() {
    final run = widget.scanning && !CsMotion.reduce(context);
    if (run && !_sweep.isAnimating) _sweep.repeat(reverse: true);
    if (!run && _sweep.isAnimating) _sweep.stop();
  }

  @override
  void dispose() {
    _sweep.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return AspectRatio(
      aspectRatio: 1,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(t.radii.sheet),
        child: Stack(
          fit: StackFit.expand,
          children: [
            widget.child,
            IgnorePointer(
              child: AnimatedBuilder(
                animation: _sweep,
                builder: (context, _) => CustomPaint(
                  painter: _FramePainter(
                    color: t.colors.onScrim,
                    accent: t.colors.primary,
                    sweep: widget.scanning && _sweep.isAnimating
                        ? Curves.easeInOut.transform(_sweep.value)
                        : null,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _FramePainter extends CustomPainter {
  _FramePainter({required this.color, required this.accent, this.sweep});
  final Color color;
  final Color accent;
  final double? sweep;

  @override
  void paint(Canvas canvas, Size size) {
    final inset = size.width * 0.14;
    final r = Rect.fromLTWH(
      inset,
      inset,
      size.width - 2 * inset,
      size.height - 2 * inset,
    );
    final len = r.width * 0.16;
    final p = Paint()
      ..color = color
      ..strokeWidth = 4
      ..strokeCap = StrokeCap.round
      ..style = PaintingStyle.stroke;
    void corner(Offset o, double dx, double dy) {
      final path = Path()
        ..moveTo(o.dx, o.dy + dy * len)
        ..lineTo(o.dx, o.dy + dy * 6)
        ..quadraticBezierTo(o.dx, o.dy, o.dx + dx * 6, o.dy)
        ..lineTo(o.dx + dx * len, o.dy);
      canvas.drawPath(path, p);
    }

    corner(r.topLeft, 1, 1);
    corner(r.topRight, -1, 1);
    corner(r.bottomLeft, 1, -1);
    corner(r.bottomRight, -1, -1);
    final s = sweep;
    if (s != null) {
      final y = r.top + r.height * s;
      final line = Rect.fromLTWH(r.left + 8, y - 1, r.width - 16, 2);
      canvas.drawRRect(
        RRect.fromRectAndRadius(line, const Radius.circular(1)),
        Paint()
          ..shader = LinearGradient(
            colors: [
              accent.withValues(alpha: 0),
              accent,
              accent.withValues(alpha: 0),
            ],
          ).createShader(line),
      );
    }
  }

  @override
  bool shouldRepaint(_FramePainter old) =>
      old.sweep != sweep || old.color != color || old.accent != accent;
}
