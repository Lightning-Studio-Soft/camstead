import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:file_selector/file_selector.dart';

/// Opens a key file the owner saved ("Import key file", ADR 0035). Faked in
/// tests.
abstract interface class KeyFilePicker {
  /// The chosen file's text; null when nothing was chosen or it isn't text.
  Future<String?> pickText();
}

/// The system's document picker (Files on iOS, the document UI on Android).
class SystemKeyFilePicker implements KeyFilePicker {
  const SystemKeyFilePicker();

  static const _types = [
    XTypeGroup(
      label: 'Key file',
      extensions: ['txt'],
      mimeTypes: ['text/plain'],
      uniformTypeIdentifiers: ['public.plain-text', 'public.text'],
    ),
  ];

  @override
  Future<String?> pickText() async {
    try {
      final file = await openFile(acceptedTypeGroups: _types);
      if (file == null) return null;
      if (await file.length() > ClipKeyring.maxFileLength) return '';
      return await file.readAsString();
    } on Object catch (e) {
      Log.w('clip-keys', 'could not open the file', e);
      return '';
    }
  }
}

/// Tests: answers [text].
class FakeKeyFilePicker implements KeyFilePicker {
  FakeKeyFilePicker([this.text]);

  String? text;
  int picks = 0;

  @override
  Future<String?> pickText() async {
    picks++;
    return text;
  }
}
