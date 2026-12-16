import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/hub/hub_repository.dart';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';
import 'package:share_plus/share_plus.dart';

/// The system share sheet (snapshots, clips, invite links, key files). Faked
/// in tests.
abstract interface class Sharer {
  Future<void> shareImage(Uint8List jpeg, {required String name});

  /// A clip's video: the cached download, or the bundled demo video.
  Future<void> shareVideo(ClipSource source, {required String name});

  /// [subject] is the email's subject when the person picks a mail app.
  Future<void> shareText(String text, {String? subject});

  /// [text] as a plain text file called [name] (save it to Files, or send
  /// it).
  Future<void> shareTextFile(String text, {required String name});
}

class SystemSharer implements Sharer {
  SystemSharer({AssetBundle? bundle}) : _bundle = bundle ?? rootBundle;

  final AssetBundle _bundle;

  @override
  Future<void> shareImage(Uint8List jpeg, {required String name}) =>
      SharePlus.instance.share(
        ShareParams(
          files: [XFile.fromData(jpeg, mimeType: 'image/jpeg', name: name)],
          fileNameOverrides: [name],
        ),
      );

  @override
  Future<void> shareVideo(ClipSource source, {required String name}) async {
    final file = switch (source) {
      ClipFile(:final path) => XFile(path, mimeType: 'video/mp4', name: name),
      ClipAsset(:final asset) => XFile.fromData(
        (await _bundle.load(asset)).buffer.asUint8List(),
        mimeType: 'video/mp4',
        name: name,
      ),
    };
    await SharePlus.instance.share(
      ShareParams(files: [file], fileNameOverrides: [name]),
    );
  }

  @override
  Future<void> shareText(String text, {String? subject}) =>
      SharePlus.instance.share(ShareParams(text: text, subject: subject));

  @override
  Future<void> shareTextFile(String text, {required String name}) =>
      SharePlus.instance.share(
        ShareParams(
          files: [
            XFile.fromData(
              utf8.encode(text),
              mimeType: 'text/plain',
              name: name,
            ),
          ],
          fileNameOverrides: [name],
        ),
      );
}

/// Computers (ADR 0109): no share sheet. Text (a link) goes to the
/// clipboard; files go where the person picks in "Save as". The screens
/// show Copy link and Download there instead of Share.
class DesktopSharer implements Sharer {
  DesktopSharer({
    AssetBundle? bundle,
    Future<String?> Function(String name)? pickPath,
  }) : _bundle = bundle ?? rootBundle,
       _pickPath = pickPath ?? _saveAs;

  final AssetBundle _bundle;
  final Future<String?> Function(String name) _pickPath;

  static Future<String?> _saveAs(String name) async =>
      (await getSaveLocation(suggestedName: name))?.path;

  Future<void> _write(String name, List<int> bytes) async {
    final path = await _pickPath(name);
    if (path == null) return;
    await File(path).writeAsBytes(bytes, flush: true);
  }

  @override
  Future<void> shareImage(Uint8List jpeg, {required String name}) =>
      _write(name, jpeg);

  @override
  Future<void> shareVideo(ClipSource source, {required String name}) async {
    final path = await _pickPath(name);
    if (path == null) return;
    switch (source) {
      case ClipFile(path: final from):
        await File(from).copy(path);
      case ClipAsset(:final asset):
        await File(path).writeAsBytes(
          (await _bundle.load(asset)).buffer.asUint8List(),
          flush: true,
        );
    }
  }

  @override
  Future<void> shareText(String text, {String? subject}) =>
      Clipboard.setData(ClipboardData(text: text));

  @override
  Future<void> shareTextFile(String text, {required String name}) =>
      _write(name, utf8.encode(text));
}

class RecordingSharer implements Sharer {
  final List<Object> shared = [];

  /// Text files shared, by name.
  final Map<String, String> textFiles = {};

  @override
  Future<void> shareImage(Uint8List jpeg, {required String name}) async =>
      shared.add(name);

  @override
  Future<void> shareVideo(ClipSource source, {required String name}) async =>
      shared.add(name);

  /// The subject of each text shared, in order (null without one).
  final List<String?> subjects = [];

  @override
  Future<void> shareText(String text, {String? subject}) async {
    shared.add(text);
    subjects.add(subject);
  }

  @override
  Future<void> shareTextFile(String text, {required String name}) async {
    shared.add(name);
    textFiles[name] = text;
  }
}
