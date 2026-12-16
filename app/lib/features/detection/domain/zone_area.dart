import 'dart:math' as math;

import 'package:camstead/core/api/dto/detection_dto.dart';

/// Painting a zone, and showing several kinds' as one for "Tune this camera"
/// (ADR 0123): each kind keeps a zone of its own, maybe on a grid of its own.
extension ZoneArea on DetectionZone {
  /// This zone on a grid of [cols] by [rows]. A cell counts when any part of
  /// it did, so nothing that counted is lost.
  DetectionZone onGrid(int cols, int rows) {
    if (cols == this.cols && rows == this.rows) return this;
    final out = StringBuffer();
    for (var r = 0; r < rows; r++) {
      final top = r * this.rows ~/ rows;
      final bottom = ((r + 1) * this.rows / rows).ceil();
      for (var c = 0; c < cols; c++) {
        final left = c * this.cols ~/ cols;
        final right = ((c + 1) * this.cols / cols).ceil();
        var any = false;
        for (var y = top; y < bottom && !any; y++) {
          for (var x = left; x < right && !any; x++) {
            any = on(x, y);
          }
        }
        out.write(any ? '1' : '0');
      }
    }
    return DetectionZone(cols: cols, rows: rows, cells: out.toString());
  }

  /// This zone after a brush stroke that adds cells ([on]) or clears them: an
  /// ellipse of [radius] (columns, rows) moved between two points, in cells
  /// (a column and a row, fractional), so a fast drag skips none. The cell
  /// under the centre always changes.
  DetectionZone stroked({
    required (double, double) from,
    required (double, double) to,
    required (double, double) radius,
    required bool on,
  }) {
    final next = cells.codeUnits.toList();
    final mark = on ? 0x31 : 0x30;
    final rc = math.max(radius.$1, 0.5);
    final rr = math.max(radius.$2, 0.5);
    final distance = math.max(
      (to.$1 - from.$1).abs() / rc,
      (to.$2 - from.$2).abs() / rr,
    );
    final steps = math.max(1, (distance * 2).ceil());
    var changed = false;
    for (var s = 0; s <= steps; s++) {
      final cx = from.$1 + (to.$1 - from.$1) * s / steps;
      final cy = from.$2 + (to.$2 - from.$2) * s / steps;
      final c0 = math.max(0, (cx - rc).floor());
      final c1 = math.min(cols - 1, (cx + rc).floor());
      final r0 = math.max(0, (cy - rr).floor());
      final r1 = math.min(rows - 1, (cy + rr).floor());
      for (var r = r0; r <= r1; r++) {
        for (var c = c0; c <= c1; c++) {
          final dx = (c + 0.5 - cx) / rc;
          final dy = (r + 0.5 - cy) / rr;
          final under = c == cx.floor() && r == cy.floor();
          if (dx * dx + dy * dy > 1 && !under) continue;
          final i = r * cols + c;
          if (next[i] != mark) {
            next[i] = mark;
            changed = true;
          }
        }
      }
    }
    return changed ? withCells(String.fromCharCodes(next)) : this;
  }

  /// Where this zone or [other] counts, on this zone's grid.
  DetectionZone union(DetectionZone other) {
    final o = other.onGrid(cols, rows);
    if (o.cells == cells) return this;
    return withCells(
      [
        for (var i = 0; i < cells.length; i++)
          if (cells[i] == '1' || o.cells[i] == '1') '1' else '0',
      ].join(),
    );
  }
}

/// Everywhere any of [zones] counts, on the first one's grid; null without
/// any. What the guide shows for the kinds picked together.
DetectionZone? unionOf(Iterable<DetectionZone> zones) =>
    zones.isEmpty ? null : zones.reduce((a, b) => a.union(b));
