import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The camera's video codec (contracts/hub-api.md, "Video codec",
/// 2026-10-18, ADR 0051): what each of its encoders sends, and a switch
/// from H.265 to H.264 (`capabilities.codecSwitch`, the owner's).

/// The codec names on the wire.
abstract final class VideoCodecs {
  static const h264 = 'h264';
  static const h265 = 'h265';
}

/// `GET /v1/cameras/{id}/codec`, and the answer to a switch.
class CameraCodec extends Equatable {
  const CameraCodec({required this.encoders, required this.canSwitch});

  factory CameraCodec.fromJson(Json j) => CameraCodec(
    encoders: (j['encoders'] as List? ?? const [])
        .map((e) => VideoEncoder.fromJson(asJson(e)))
        .toList(),
    canSwitch: j['canSwitch'] as bool? ?? false,
  );

  /// The camera's video encoders, largest picture first.
  final List<VideoEncoder> encoders;

  /// An encoder sends H.265 and can send H.264 instead.
  final bool canSwitch;

  /// An encoder sends H.265.
  bool get sendsH265 => encoders.any((e) => e.codec == VideoCodecs.h265);

  Json toJson() => {
    'encoders': [for (final e in encoders) e.toJson()],
    'canSwitch': canSwitch,
  };

  @override
  List<Object?> get props => [encoders, canSwitch];
}

/// One of the camera's video encoders.
class VideoEncoder extends Equatable {
  const VideoEncoder({
    required this.codec,
    required this.width,
    required this.height,
    required this.fps,
    this.codecs = const [],
    this.stream,
  });

  factory VideoEncoder.fromJson(Json j) => VideoEncoder(
    codec: j['codec'] as String,
    width: (j['width'] as num).toInt(),
    height: (j['height'] as num).toInt(),
    fps: (j['fps'] as num).toInt(),
    codecs: asStrings(j['codecs']),
    stream: j['stream'] == null ? null : StreamKind.fromWire(j['stream']),
  );

  /// `h264`, `h265`, `jpeg`, or `unknown`.
  final String codec;
  final int width;
  final int height;
  final int fps;

  /// What it can send, as the camera lists it (empty: it didn't say).
  final List<String> codecs;

  /// The hub's stream that comes from it, if one does.
  final StreamKind? stream;

  Json toJson() => {
    'codec': codec,
    'width': width,
    'height': height,
    'fps': fps,
    'codecs': codecs,
    if (stream case final s?) 'stream': s.name,
  };

  @override
  List<Object?> get props => [codec, width, height, fps, codecs, stream];
}

/// `PUT /v1/cameras/{id}/codec`: only `h264`.
class CodecRequest extends Equatable {
  const CodecRequest({this.codec = VideoCodecs.h264});

  factory CodecRequest.fromJson(Json j) =>
      CodecRequest(codec: j['codec'] as String);

  final String codec;

  Json toJson() => {'codec': codec};

  @override
  List<Object?> get props => [codec];
}
