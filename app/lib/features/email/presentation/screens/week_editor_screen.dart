import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// What the week editor gets from the email or FTP page.
class WeekEditorArgs {
  const WeekEditorArgs({
    required this.title,
    required this.week,
    required this.editable,
  });

  final String title;
  final AlarmWeek week;
  final bool editable;
}

class WeekEditorState extends Equatable {
  const WeekEditorState({required this.hours, required this.original});

  /// 168 × `0`/`1`, Sunday 00:00 first (the camera's week).
  final String hours;
  final String original;

  bool get dirty => hours != original;
  bool on(int day, int hour) => hours.codeUnitAt(day * 24 + hour) == 0x31;
  bool get all => !hours.contains('0');
  bool get none => !hours.contains('1');

  @override
  List<Object?> get props => [hours, original];
}

/// The hours of a week a camera mails or uploads for one trigger: a tap
/// switches an hour, a drag paints what the first hour became.
class WeekEditorCubit extends Cubit<WeekEditorState> {
  WeekEditorCubit(String hours)
    : super(WeekEditorState(hours: hours, original: hours));

  /// What the current drag paints.
  bool? _painting;

  String _set(String hours, int day, int hour, {required bool on}) {
    final i = day * 24 + hour;
    return hours.replaceRange(i, i + 1, on ? '1' : '0');
  }

  /// A drag (or a tap) starts on an hour: it switches, and the rest of the
  /// drag paints the same.
  void start(int day, int hour) {
    final on = !state.on(day, hour);
    _painting = on;
    emit(
      WeekEditorState(
        hours: _set(state.hours, day, hour, on: on),
        original: state.original,
      ),
    );
  }

  void paint(int day, int hour) {
    final on = _painting;
    if (on == null || state.on(day, hour) == on) return;
    emit(
      WeekEditorState(
        hours: _set(state.hours, day, hour, on: on),
        original: state.original,
      ),
    );
  }

  void end() => _painting = null;

  void fill({required bool on}) => emit(
    WeekEditorState(
      hours: (on ? '1' : '0') * weekHours,
      original: state.original,
    ),
  );
}

class WeekEditorScreen extends StatelessWidget {
  const WeekEditorScreen({required this.args, super.key});
  final WeekEditorArgs args;

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) => WeekEditorCubit(args.week.hours),
    child: WeekEditorView(args: args),
  );
}

/// Rows from Monday, as the app's other schedules show days; the camera's
/// own week starts on Sunday.
int _dataDay(int row) => (row + 1) % 7;

class WeekEditorView extends StatelessWidget {
  const WeekEditorView({required this.args, super.key});
  final WeekEditorArgs args;

  Future<void> _leave(BuildContext context) async {
    final l = context.l10n;
    final discard = await showCsConfirm(
      context,
      title: l.emailUnsaved,
      confirmLabel: l.emailDiscard,
      cancelLabel: l.emailKeepEditing,
      confirmKey: const Key('week.discard'),
    );
    if (discard && context.mounted) context.pop();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocBuilder<WeekEditorCubit, WeekEditorState>(
      builder: (context, s) {
        final cubit = context.read<WeekEditorCubit>();
        final edit = args.editable;
        return PopScope(
          canPop: !s.dirty,
          onPopInvokedWithResult: (didPop, _) {
            if (!didPop) unawaited(_leave(context));
          },
          child: Scaffold(
            appBar: CsAppBar(title: Text(l.emailWeekTitle(args.title))),
            body: SafeArea(
              left: false,
              right: false,
              child: ListView(
                padding: CsLayout.inset(
                  context,
                  const EdgeInsets.fromLTRB(
                    CsSpace.screen,
                    CsSpace.s8,
                    CsSpace.screen,
                    CsSpace.s32,
                  ),
                ),
                children: [
                  if (!edit)
                    CsNotice(
                      l.emailOwnerOnly,
                      key: const Key('week.ownerOnly'),
                    ),
                  WeekGrid(
                    key: const Key('week.grid'),
                    state: s,
                    onStart: edit ? cubit.start : null,
                    onPaint: edit ? cubit.paint : null,
                    onEnd: edit ? cubit.end : null,
                  ),
                  if (edit) ...[
                    const SizedBox(height: CsSpace.s12),
                    Text(
                      l.emailWeekHelper,
                      style: t.text.caption,
                      textAlign: TextAlign.center,
                    ),
                    const SizedBox(height: CsSpace.s16),
                    Row(
                      children: [
                        Expanded(
                          child: CsButton.secondary(
                            key: const Key('week.all'),
                            icon: CsIcons.selectionAll,
                            label: l.emailWeekAll,
                            onPressed: s.all
                                ? null
                                : () => cubit.fill(on: true),
                          ),
                        ),
                        const SizedBox(width: CsSpace.s12),
                        Expanded(
                          child: CsButton.secondary(
                            key: const Key('week.clear'),
                            icon: CsIcons.selectionSlash,
                            label: l.emailWeekClear,
                            onPressed: s.none
                                ? null
                                : () => cubit.fill(on: false),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: CsSpace.s24),
                    CsButton(
                      key: const Key('week.save'),
                      label: l.commonSave,
                      onPressed: s.dirty ? () => context.pop(s.hours) : null,
                    ),
                  ],
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

/// Seven rows of 24 hours, Monday first; on hours in the primary color.
class WeekGrid extends StatelessWidget {
  const WeekGrid({
    required this.state,
    this.onStart,
    this.onPaint,
    this.onEnd,
    super.key,
  });

  final WeekEditorState state;
  final void Function(int day, int hour)? onStart;
  final void Function(int day, int hour)? onPaint;
  final VoidCallback? onEnd;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final locale = Localizations.localeOf(context).toString();
    final caption = t.text.caption.copyWith(color: t.colors.inkMuted);
    // Day names and rows grow with the text size.
    final text = MediaQuery.textScalerOf(context);
    final labelWidth = text.scale(36).clamp(40.0, 96.0) + CsSpace.s8;
    final line = text.scale(caption.fontSize ?? 12) * 1.35;
    return LayoutBuilder(
      builder: (context, box) {
        final width = box.maxWidth - labelWidth;
        final cell = width / 24;
        final rowHeight = math.max((cell * 1.6).clamp(24.0, 40.0), line + 4);
        (int, int)? at(Offset p) {
          final col = (p.dx / cell).floor();
          final row = (p.dy / rowHeight).floor();
          if (col < 0 || col > 23 || row < 0 || row > 6) return null;
          return (_dataDay(row), col);
        }

        final grid = CustomPaint(
          size: Size(width, rowHeight * 7),
          painter: _WeekPainter(
            state: state,
            rowHeight: rowHeight,
            on: t.colors.primary,
            off: t.colors.line,
            gap: t.colors.surface,
            radius: t.radii.xs / 2,
          ),
        );
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Padding(
              padding: EdgeInsets.only(left: labelWidth),
              child: SizedBox(
                width: width,
                child: Row(
                  children: [
                    for (final h in [0, 6, 12, 18])
                      SizedBox(
                        width: cell * 6,
                        child: Text('$h'.padLeft(2, '0'), style: caption),
                      ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: CsSpace.s4),
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(
                  width: labelWidth,
                  child: Column(
                    children: [
                      for (final d in Weekday.values)
                        SizedBox(
                          height: rowHeight,
                          child: Align(
                            alignment: Alignment.centerLeft,
                            child: Text(
                              weekdayShort(d, locale),
                              style: caption,
                              maxLines: 1,
                              overflow: TextOverflow.clip,
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
                if (onStart == null)
                  grid
                else
                  RawGestureDetector(
                    gestures: {
                      EagerPan: GestureRecognizerFactoryWithHandlers<EagerPan>(
                        EagerPan.new,
                        (r) => r
                          ..onDown = ((d) {
                            if (at(d.localPosition) case (final day, final h)) {
                              onStart!(day, h);
                            }
                          })
                          ..onUpdate = ((d) {
                            if (at(d.localPosition) case (final day, final h)) {
                              onPaint?.call(day, h);
                            }
                          })
                          ..onEnd = ((_) => onEnd?.call())
                          ..onCancel = (() => onEnd?.call()),
                      ),
                    },
                    child: grid,
                  ),
              ],
            ),
          ],
        );
      },
    );
  }
}

class _WeekPainter extends CustomPainter {
  _WeekPainter({
    required this.state,
    required this.rowHeight,
    required this.on,
    required this.off,
    required this.gap,
    required this.radius,
  });

  final WeekEditorState state;
  final double rowHeight;
  final Color on;
  final Color off;
  final Color gap;

  /// Each hour's corners (the theme's radius scale).
  final double radius;

  @override
  void paint(Canvas canvas, Size size) {
    final cell = size.width / 24;
    final onPaint = Paint()..color = on;
    final offPaint = Paint()..color = off;
    for (var row = 0; row < 7; row++) {
      final day = _dataDay(row);
      for (var h = 0; h < 24; h++) {
        final r = Rect.fromLTWH(
          h * cell + 1,
          row * rowHeight + 2,
          cell - 2,
          rowHeight - 4,
        );
        canvas.drawRRect(
          RRect.fromRectAndRadius(r, Radius.circular(radius)),
          state.on(day, h) ? onPaint : offPaint,
        );
      }
    }
    // A gap every six hours, so the day reads in quarters.
    final divider = Paint()
      ..color = gap
      ..strokeWidth = 2;
    for (final h in [6, 12, 18]) {
      canvas.drawLine(
        Offset(h * cell, 0),
        Offset(h * cell, size.height),
        divider,
      );
    }
  }

  @override
  bool shouldRepaint(_WeekPainter old) =>
      old.state != state ||
      old.rowHeight != rowHeight ||
      old.on != on ||
      old.off != off ||
      old.gap != gap ||
      old.radius != radius;
}
