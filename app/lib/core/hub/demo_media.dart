import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// Demo card and sounds (contracts/hub-api.md, "The camera's card" and
/// "Sounds", 2026-10-17): the living room's E1 Pro has a ready 512 GB card
/// that overwrites, a speaker and talk; the front door is a doorbell with
/// its button sound and two chimes, one of them offline.

CameraCard demoCard(String cameraId) => const CameraCard(
  revision: 'demo-card',
  state: CardState.ready,
  capacityMib: 488095,
  freeMib: 304570,
  overwrite: true,
  streams: [StreamKind.main, StreamKind.sub],
);

/// A new card, which records nothing until it's formatted.
const demoCardUnformatted = CameraCard(
  revision: 'demo-card-new',
  state: CardState.unformatted,
  capacityMib: 30436,
  freeMib: 0,
  overwrite: true,
  streams: [StreamKind.main, StreamKind.sub],
);

CameraSounds demoSounds(String cameraId) => cameraId == DemoHub.doorId
    ? const CameraSounds(
        revision: 'demo-sounds-door',
        volumes: [
          SoundVolume(
            kind: VolumeKind.speaker,
            level: DetectionLevel(value: 80, min: 0, max: 100),
          ),
          SoundVolume(
            kind: VolumeKind.talk,
            level: DetectionLevel(value: 70, min: 0, max: 100),
          ),
          SoundVolume(
            kind: VolumeKind.doorbell,
            level: DetectionLevel(value: 60, min: 0, max: 100),
          ),
        ],
        doorbellButton: true,
        chimes: [
          Chime(
            id: 3,
            name: 'Hall',
            online: true,
            volume: DetectionLevel(value: 3, min: 0, max: 4),
            led: true,
            tunes: [
              ChimeTune(kind: Detection.visitor, tune: 'pianokey'),
              ChimeTune(kind: Detection.motion, tune: null),
              ChimeTune(kind: Detection.person, tune: 'moonlight'),
            ],
          ),
          Chime(id: 5, name: 'Kitchen', online: false),
        ],
      )
    : const CameraSounds(
        revision: 'demo-sounds',
        volumes: [
          SoundVolume(
            kind: VolumeKind.speaker,
            level: DetectionLevel(value: 90, min: 0, max: 100),
          ),
          SoundVolume(
            kind: VolumeKind.talk,
            level: DetectionLevel(value: 80, min: 0, max: 100),
          ),
        ],
      );
