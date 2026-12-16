import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/features/detection/domain/zone_area.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class ZoneEditorState extends Equatable {
  const ZoneEditorState({
    required this.zone,
    required this.original,
    this.erase = false,
  });

  final DetectionZone zone;

  /// What the camera has: Save only once something differs.
  final DetectionZone original;

  /// The finger clears cells instead of adding them.
  final bool erase;

  bool get dirty => zone != original;

  ZoneEditorState copyWith({DetectionZone? zone, bool? erase}) =>
      ZoneEditorState(
        zone: zone ?? this.zone,
        original: original,
        erase: erase ?? this.erase,
      );

  @override
  List<Object?> get props => [zone, original, erase];
}

/// Painting a detection zone with a finger, the Reolink way: cells under
/// the brush are added (Draw) or cleared (Erase); All and Clear do every
/// cell. Positions are in cells (a column and a row, fractional).
class ZoneEditorCubit extends Cubit<ZoneEditorState> {
  ZoneEditorCubit(DetectionZone zone)
    : super(ZoneEditorState(zone: zone, original: zone));

  void setErase({required bool erase}) => emit(state.copyWith(erase: erase));

  void fill({required bool on}) {
    final z = state.zone;
    emit(state.copyWith(zone: DetectionZone.filled(z.cols, z.rows, on: on)));
  }

  /// Paints an ellipse of [radiusCols] × [radiusRows] cells around
  /// ([col], [row]); the cell under its centre always.
  void brush(double col, double row, double radiusCols, double radiusRows) =>
      stroke(col, row, col, row, radiusCols, radiusRows);

  /// A brush stroke from one point to the next ([ZoneArea.stroked]).
  void stroke(
    double fromCol,
    double fromRow,
    double toCol,
    double toRow,
    double radiusCols,
    double radiusRows,
  ) {
    final z = state.zone.stroked(
      from: (fromCol, fromRow),
      to: (toCol, toRow),
      radius: (radiusCols, radiusRows),
      on: !state.erase,
    );
    if (z != state.zone) emit(state.copyWith(zone: z));
  }
}
