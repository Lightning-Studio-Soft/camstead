import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/detection/presentation/cubit/privacy_masks_cubit.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:flutter/material.dart';

/// Privacy masks over the picture: solid while masks are on, see-through
/// while off. With [editable], a touch selects an area, a drag moves it and
/// a drag from one of the selected area's corners resizes it.
class MaskCanvas extends StatefulWidget {
  const MaskCanvas({
    required this.areas,
    required this.selected,
    required this.enabled,
    this.editable = false,
    this.onSelect,
    this.onMove,
    this.onResize,
    super.key,
  });

  final List<MaskArea> areas;
  final int? selected;
  final bool enabled;
  final bool editable;
  final ValueChanged<int?>? onSelect;
  final void Function(int index, double dx, double dy)? onMove;
  final void Function(int index, MaskCorner corner, double dx, double dy)?
  onResize;

  @override
  State<MaskCanvas> createState() => _MaskCanvasState();
}

/// How close (logical pixels) a touch must land to grab a corner.
const _grab = 24.0;

class _MaskCanvasState extends State<MaskCanvas> {
  int? _dragging;
  MaskCorner? _corner;

  Rect _rect(MaskArea a, Size s) => Rect.fromLTWH(
    a.x * s.width,
    a.y * s.height,
    a.width * s.width,
    a.height * s.height,
  );

  MaskCorner? _cornerAt(Rect r, Offset p) {
    final corners = {
      MaskCorner.topLeft: r.topLeft,
      MaskCorner.topRight: r.topRight,
      MaskCorner.bottomLeft: r.bottomLeft,
      MaskCorner.bottomRight: r.bottomRight,
    };
    for (final e in corners.entries) {
      if ((e.value - p).distance <= _grab) return e.key;
    }
    return null;
  }

  void _down(Offset p, Size size) {
    _dragging = null;
    _corner = null;
    final selected = widget.selected;
    if (selected != null && selected < widget.areas.length) {
      final corner = _cornerAt(_rect(widget.areas[selected], size), p);
      if (corner != null) {
        _dragging = selected;
        _corner = corner;
        return;
      }
    }
    // The topmost area under the finger (the last drawn).
    for (var i = widget.areas.length - 1; i >= 0; i--) {
      if (_rect(widget.areas[i], size).inflate(4).contains(p)) {
        _dragging = i;
        if (i != selected) widget.onSelect?.call(i);
        return;
      }
    }
    widget.onSelect?.call(null);
  }

  void _update(Offset delta, Size size) {
    final i = _dragging;
    if (i == null || size.isEmpty) return;
    final dx = delta.dx / size.width;
    final dy = delta.dy / size.height;
    final corner = _corner;
    if (corner != null) {
      widget.onResize?.call(i, corner, dx, dy);
    } else {
      widget.onMove?.call(i, dx, dy);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    return LayoutBuilder(
      builder: (context, box) {
        final size = box.biggest;
        final layers = Stack(
          children: [
            for (final (i, a) in widget.areas.indexed)
              Positioned.fromRect(
                rect: _rect(a, size),
                child: _Area(
                  key: Key('masks.area.$i'),
                  number: i + 1,
                  selected: i == widget.selected,
                  enabled: widget.enabled,
                ),
              ),
            if (widget.editable &&
                widget.selected != null &&
                widget.selected! < widget.areas.length)
              for (final corner in MaskCorner.values)
                _Handle(
                  key: Key('masks.corner.${corner.name}'),
                  at: _cornerOf(
                    _rect(widget.areas[widget.selected!], size),
                    corner,
                  ),
                  color: c.primary,
                  border: c.onPrimary,
                ),
          ],
        );
        if (!widget.editable) return layers;
        return RawGestureDetector(
          behavior: HitTestBehavior.opaque,
          gestures: {
            EagerPan: GestureRecognizerFactoryWithHandlers<EagerPan>(
              EagerPan.new,
              (r) => r
                ..onDown = ((d) => _down(d.localPosition, size))
                ..onUpdate = ((d) => _update(d.delta, size))
                ..onEnd = ((_) => _dragging = null)
                ..onCancel = (() => _dragging = null),
            ),
          },
          child: SizedBox.fromSize(size: size, child: layers),
        );
      },
    );
  }

  static Offset _cornerOf(Rect r, MaskCorner corner) => switch (corner) {
    MaskCorner.topLeft => r.topLeft,
    MaskCorner.topRight => r.topRight,
    MaskCorner.bottomLeft => r.bottomLeft,
    MaskCorner.bottomRight => r.bottomRight,
  };
}

class _Area extends StatelessWidget {
  const _Area({
    required this.number,
    required this.selected,
    required this.enabled,
    super.key,
  });

  final int number;
  final bool selected;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    return AnimatedContainer(
      duration: CsMotion.of(context, CsMotion.fast),
      decoration: BoxDecoration(
        color: c.scrim.withValues(alpha: enabled ? 0.92 : 0.45),
        border: Border.all(
          color: selected ? c.primary : c.onScrim.withValues(alpha: 0.7),
          width: selected ? 2.5 : 1.5,
        ),
      ),
      alignment: Alignment.center,
      child: FittedBox(
        child: Padding(
          padding: const EdgeInsets.all(CsSpace.s4),
          child: Text(
            '$number',
            style: t.text.label.copyWith(color: c.onScrim),
          ),
        ),
      ),
    );
  }
}

class _Handle extends StatelessWidget {
  const _Handle({
    required this.at,
    required this.color,
    required this.border,
    super.key,
  });

  final Offset at;
  final Color color;
  final Color border;

  static const _size = 18.0;

  @override
  Widget build(BuildContext context) => Positioned(
    left: at.dx - _size / 2,
    top: at.dy - _size / 2,
    width: _size,
    height: _size,
    child: IgnorePointer(
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: color,
          shape: BoxShape.circle,
          border: Border.all(color: border, width: 2),
          boxShadow: context.cs.shadowSoft,
        ),
      ),
    ),
  );
}
