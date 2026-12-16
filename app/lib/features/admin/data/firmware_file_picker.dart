import 'dart:typed_data';

import 'package:camstead/core/logging/log.dart';
import 'package:file_selector/file_selector.dart';

/// A firmware file the owner picked: its name and bytes.
class PickedFirmware {
  const PickedFirmware(this.name, this.bytes);
  final String name;
  final Uint8List bytes;
}

/// Opens a firmware file from the phone (downloaded from the camera
/// maker's site). Faked in tests.
abstract interface class FirmwareFilePicker {
  /// Null when nothing was chosen; [PickedFirmware.bytes] empty when the
  /// file couldn't be read or is too large.
  Future<PickedFirmware?> pick();
}

/// The system's document picker. Firmware files (`.pak`) have no type of
/// their own, so any file can be picked; the app and the hub check it.
class SystemFirmwareFilePicker implements FirmwareFilePicker {
  const SystemFirmwareFilePicker();

  /// The hub takes at most 128 MB.
  static const int maxBytes = 128 << 20;

  static const _types = [
    XTypeGroup(
      label: 'Firmware',
      extensions: ['pak', 'paks'],
      mimeTypes: ['application/octet-stream'],
      uniformTypeIdentifiers: ['public.data'],
    ),
  ];

  @override
  Future<PickedFirmware?> pick() async {
    try {
      final file = await openFile(acceptedTypeGroups: _types);
      if (file == null) return null;
      if (await file.length() > maxBytes) {
        return PickedFirmware(file.name, Uint8List(0));
      }
      return PickedFirmware(file.name, await file.readAsBytes());
    } on Object catch (e) {
      Log.w('firmware', 'could not open the file', e);
      return PickedFirmware('', Uint8List(0));
    }
  }
}

/// Tests: answers [file].
class FakeFirmwareFilePicker implements FirmwareFilePicker {
  FakeFirmwareFilePicker([this.file]);

  PickedFirmware? file;
  int picks = 0;

  @override
  Future<PickedFirmware?> pick() async {
    picks++;
    return file;
  }
}
