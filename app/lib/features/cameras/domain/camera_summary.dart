import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:equatable/equatable.dart';

/// What a camera is set to do, in a few words: the live view's tiles
/// ("Detection: People, pets", "Siren: Off", "Recording: Events") and
/// Camera settings' row values (2026-12-04; finding 17).
///
/// Each part is null when it isn't known: not read yet, or the hub said no
/// (a member, an older hub). A tile or row then shows no value.
class CameraSummary extends Equatable {
  const CameraSummary({this.kinds, this.sirenAuto, this.record, this.sound});

  /// The detection kinds that are on, most telling first ([kindOrder]):
  /// the camera's own, the hub's local AI (ADR 0113) and its sound
  /// detection (ADR 0117). Empty: detection is off.
  final List<String>? kinds;

  /// The camera sounds its siren on its own alarms. Null also when the
  /// camera has no such setting.
  final bool? sirenAuto;

  /// What the hub records of it (ADR 0036).
  final LocalRecord? record;

  /// Sound alerts (loud sounds or crying) are on.
  final bool? sound;

  static const unknown = CameraSummary();

  @override
  List<Object?> get props => [kinds, sirenAuto, record, sound];
}

/// Reads a [CameraSummary] from the hub: every part at once, each on its
/// own (one that fails leaves only its part unknown). Owners and admins
/// only: members can't read these settings.
class CameraSummaryReader {
  const CameraSummaryReader(this.hub);
  final HubRepository hub;

  Future<CameraSummary> read(Camera camera) async {
    final id = camera.id;
    final caps = camera.capabilities;
    final hasVideo = camera.streams.isNotEmpty;
    final detection = caps.detectionSettings ? hub.detection(id) : null;
    final ai = hub.ai();
    final sound = hasVideo ? hub.soundDetection(id) : null;
    final siren = caps.siren && caps.sirenSettings
        ? hub.sirenSettings(id)
        : null;
    final record = hub.localRecording(id);

    final kinds = <String>{};
    var known = true;
    if (detection != null) {
      switch (await detection) {
        case Ok(:final value):
          // A kind with no switch of its own is always on.
          for (final t in value.types) {
            if (t.enabled ?? true) kinds.add(t.kind);
          }
        case Err():
          known = false;
      }
    } else {
      // No settings of its own: what it reports is what counts.
      kinds.addAll(caps.detections);
    }
    if ((await ai).valueOrNull?.task(AiTaskName.detection) case final t?
        when t.on && t.allowed) {
      kinds.addAll(const [Detection.person, Detection.vehicle, Detection.pet]);
    }
    final heard = sound == null ? null : (await sound).valueOrNull;
    if (heard != null && heard.unavailable == null) {
      if (heard.loud) kinds.add(Detection.sound);
      if (heard.cry && heard.cryUnavailable == null) kinds.add(Detection.cry);
    }
    final sirenOn = siren == null ? null : (await siren).valueOrNull?.enabled;
    final plan = (await record).valueOrNull?.plan.record;
    return CameraSummary(
      kinds: known
          ? [
              for (final k in kindOrder)
                if (kinds.contains(k)) k,
            ]
          : null,
      sirenAuto: sirenOn,
      record: plan,
      sound: heard == null || heard.unavailable != null ? null : heard.any,
    );
  }
}
