import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum PasswordRowStatus { idle, saving, saved, failed }

/// One camera's line in the passwords sheet.
class PasswordRow extends Equatable {
  const PasswordRow({
    required this.camera,
    this.status = PasswordRowStatus.idle,
    this.failure,
  });

  final Camera camera;
  final PasswordRowStatus status;

  /// Why the last try failed (a wrong password, say).
  final AppFailure? failure;

  PasswordRow copyWith({
    required PasswordRowStatus status,
    Camera? camera,
    AppFailure? failure,
  }) => PasswordRow(
    camera: camera ?? this.camera,
    status: status,
    failure: failure,
  );

  @override
  List<Object?> get props => [camera, status, failure];
}

class CameraPasswordsState extends Equatable {
  const CameraPasswordsState(this.rows);

  final List<PasswordRow> rows;

  bool get allSaved => rows.every((r) => r.status == PasswordRowStatus.saved);

  @override
  List<Object?> get props => [rows];
}

/// The cameras whose password the hub lost or that refuse it (ADR 0044):
/// one line each, a password given again kept only when the camera takes
/// it. The list stays as it opened, so a line shows "Saved" once done.
class CameraPasswordsCubit extends Cubit<CameraPasswordsState> {
  CameraPasswordsCubit({
    required HubRepository hub,
    required List<Camera> cameras,
  }) : _hub = hub,
       super(
         CameraPasswordsState([
           for (final c in cameras) PasswordRow(camera: c),
         ]),
       );

  final HubRepository _hub;

  Future<void> save(String cameraId, String password) async {
    final row = state.rows.where((r) => r.camera.id == cameraId).firstOrNull;
    if (row == null ||
        password.isEmpty ||
        row.status == PasswordRowStatus.saving ||
        row.status == PasswordRowStatus.saved) {
      return;
    }
    _put(cameraId, (r) => r.copyWith(status: PasswordRowStatus.saving));
    // A Tapo camera's line takes the TP-Link password (ADR 0059); its
    // Camera Account stays as the hub has it.
    final result = row.camera.takesCloudPassword
        ? await _hub.setCameraPassword(cameraId, '', cloudPassword: password)
        : await _hub.setCameraPassword(cameraId, password);
    if (isClosed) return;
    switch (result) {
      case Ok(:final value):
        _put(
          cameraId,
          (r) => r.copyWith(camera: value, status: PasswordRowStatus.saved),
        );
      case Err(:final failure):
        _put(
          cameraId,
          (r) => r.copyWith(status: PasswordRowStatus.failed, failure: failure),
        );
    }
  }

  void _put(String id, PasswordRow Function(PasswordRow) change) => emit(
    CameraPasswordsState([
      for (final r in state.rows)
        if (r.camera.id == id) change(r) else r,
    ]),
  );
}
