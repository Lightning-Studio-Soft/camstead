import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cameras/domain/camera_summary.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// One camera's [CameraSummary]: read on [load], again on [refresh] (back
/// from one of its settings pages). Owners and admins only.
class CameraSummaryCubit extends Cubit<CameraSummary> {
  CameraSummaryCubit(HubRepository hub)
    : _reader = CameraSummaryReader(hub),
      super(CameraSummary.unknown);

  final CameraSummaryReader _reader;
  Camera? _camera;

  Future<void> load(Camera camera) async {
    _camera = camera;
    final s = await _reader.read(camera);
    if (!isClosed) emit(s);
  }

  Future<void> refresh() async {
    if (_camera case final c?) await load(c);
  }
}
