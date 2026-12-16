import 'package:camstead/core/api/dto/camera_settings_dto.dart';

/// Synthetic values only: screenshots never need a connection to a real home.
CameraSettings demoCameraSettings(String section) {
  CameraSetting toggle(String id, {bool enabled = true}) => CameraSetting(
    id: id,
    kind: CameraSettingKind.toggle,
    value: enabled,
    writable: true,
  );
  CameraSetting number(String id, int value, int min, int max) => CameraSetting(
    id: id,
    kind: CameraSettingKind.number,
    value: value,
    writable: true,
    min: min,
    max: max,
  );
  CameraSetting choice(String id, Object value, List<Object> options) =>
      CameraSetting(
        id: id,
        kind: CameraSettingKind.choice,
        value: value,
        writable: true,
        options: options,
      );
  CameraSetting info(String id, Object value) => CameraSetting(
    id: id,
    kind: CameraSettingKind.info,
    value: value,
    writable: false,
  );
  CameraSetting text(String id, String value) => CameraSetting(
    id: id,
    kind: CameraSettingKind.text,
    value: value,
    writable: true,
    maxLength: 127,
  );
  final fields = switch (section) {
    'sounds' => [number('speakerVolume', 50, 0, 100), toggle('recordAudio')],
    // ---- display (2026-10-17): each stream, the picture, the image
    // processor and the overlays, in the hub's order (like the E1 Pro's).
    'display' => [
      choice('hdResolution', '2880*1616', [
        '2880*1616',
        '2560*1440',
        '2304*1296',
      ]),
      choice('hdFps', 20, [20, 15, 10]),
      choice('hdBitrate', 3072, [2048, 3072, 4096]),
      number('hdKeyframe', 2, 1, 2),
      info('sdResolution', '896*512'),
      choice('sdFps', 10, [15, 10, 7]),
      choice('sdBitrate', 1024, [512, 768, 1024]),
      number('sdKeyframe', 4, 1, 4),
      number('brightness', 128, 0, 255),
      number('contrast', 128, 0, 255),
      number('saturation', 128, 0, 255),
      number('sharpness', 128, 0, 255),
      choice('dayNight', 'Auto', ['Auto', 'Color', 'Black&White']),
      number('dayNightThreshold', 50, 0, 100),
      toggle('mirror', enabled: false),
      toggle('flip', enabled: false),
      choice('antiFlicker', '60HZ', ['Other', '50HZ', '60HZ', 'Off']),
      choice('backlight', 'Off', ['Off', 'BackLightControl']),
      toggle('constantFrameRate', enabled: false),
      toggle('showName'),
      toggle('showTime'),
      toggle('watermark', enabled: false),
    ],
    'lights' => [
      choice('infrared', 'Auto', ['Auto', 'Off']),
      choice('statusLight', 'On', ['On', 'Off']),
    ],
    'recording' => [
      toggle('recordingEnabled'),
      toggle('overwrite'),
      toggle('preRecording'),
      choice('postRecording', '15 Seconds', [
        '15 Seconds',
        '30 Seconds',
        '1 Minute',
      ]),
      toggle('recordAlways', enabled: false),
    ],
    'tracking' => [
      toggle('autoTracking'),
      choice('trackingStop', 20, [10, 20, 30, 60]),
      choice('trackingLost', 20, [10, 20, 30, 60]),
    ],
    'maintenance' => [
      toggle('autoReboot', enabled: false),
      choice('rebootDay', 'Sunday', [
        'Everyday',
        'Sunday',
        'Monday',
        'Tuesday',
        'Wednesday',
        'Thursday',
        'Friday',
        'Saturday',
      ]),
      number('rebootHour', 2, 0, 23),
      number('rebootMinute', 0, 0, 59),
    ],
    'time' => [
      toggle('ntpEnabled'),
      text('ntpServer', 'pool.ntp.org'),
      number('ntpPort', 123, 1, 65535),
      number('ntpInterval', 1440, 60, 65535),
    ],
    'device' => [
      info('deviceName', 'Living Room'),
      info('model', 'Demo camera'),
      info('hardware', 'Demo 1'),
      info('firmware', '1.0.0'),
      info('buildDate', '2026-10-01'),
      info('serial', 'DEMO-0001'),
    ],
    'network' => [
      info('activeLink', 'Wi-Fi'),
      info('addressMode', 'DHCP'),
      info('ipAddress', '192.0.2.10'),
      info('subnetMask', '255.255.255.0'),
      info('gateway', '192.0.2.1'),
      info('dnsPrimary', '192.0.2.1'),
      info('wifiSignal', 4),
    ],
    'storage' => [
      info('cardCapacity', 122880),
      info('cardFree', 81920),
      info('cardMounted', 1),
      info('cardFormatted', 1),
    ],
    _ => <CameraSetting>[],
  };
  return CameraSettings(section: section, fields: fields);
}
