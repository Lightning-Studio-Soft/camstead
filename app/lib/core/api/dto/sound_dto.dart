import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// `GET /v1/cameras/{id}/sound-detection` (ADR 0117): the sound alerts the
/// hub hears itself in the camera's sound, `sound` (a loud sound) and `cry`.
class SoundDetection extends Equatable {
  const SoundDetection({
    required this.loud,
    required this.cry,
    required this.sensitivity,
    this.unavailable,
    this.cryUnavailable,
  });

  factory SoundDetection.fromJson(Json j) => SoundDetection(
    loud: j['loud'] == true,
    cry: j['cry'] == true,
    sensitivity: asInt(j['sensitivity'], 50),
    unavailable: j['unavailable'] as String?,
    cryUnavailable: j['cryUnavailable'] as String?,
  );

  final bool loud;
  final bool cry;

  /// 1..100.
  final int sensitivity;

  /// Why the hub can't listen to this camera: `on_demand`, `no_video`.
  final String? unavailable;

  /// Why crying isn't heard on this hub: `slow`, `no_model`, `failed`.
  final String? cryUnavailable;

  static const minSensitivity = 1;
  static const maxSensitivity = 100;

  bool get any => loud || cry;

  SoundDetection applied(SoundDetectionPatch p) => SoundDetection(
    loud: p.loud ?? loud,
    cry: p.cry ?? cry,
    sensitivity: p.sensitivity ?? sensitivity,
    unavailable: unavailable,
    cryUnavailable: cryUnavailable,
  );

  Json toJson() => {
    'loud': loud,
    'cry': cry,
    'sensitivity': sensitivity,
    'unavailable': ?unavailable,
    'cryUnavailable': ?cryUnavailable,
  };

  @override
  List<Object?> get props => [
    loud,
    cry,
    sensitivity,
    unavailable,
    cryUnavailable,
  ];
}

/// `PUT /v1/cameras/{id}/sound-detection`: each field given changes.
class SoundDetectionPatch extends Equatable {
  const SoundDetectionPatch({this.loud, this.cry, this.sensitivity});

  factory SoundDetectionPatch.fromJson(Json j) => SoundDetectionPatch(
    loud: j['loud'] as bool?,
    cry: j['cry'] as bool?,
    sensitivity: j['sensitivity'] as int?,
  );

  final bool? loud;
  final bool? cry;
  final int? sensitivity;

  Json toJson() => {'loud': ?loud, 'cry': ?cry, 'sensitivity': ?sensitivity};

  @override
  List<Object?> get props => [loud, cry, sensitivity];
}
