import 'dart:io';

import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';
import 'package:gal/gal.dart';
import 'package:path_provider/path_provider.dart';
import 'package:permission_handler/permission_handler.dart'
    show openAppSettings;

/// How saving to the phone's gallery went.
enum SaveOutcome {
  saved,

  /// The person said no to adding to Photos (or turned it off in Settings).
  denied,

  /// The phone is out of space.
  noSpace,

  /// The gallery doesn't take this file.
  unsupported,
  failed,

  /// The person closed the "Save as" dialog (computers): nothing to say.
  cancelled,
}

/// Downloads to Photos (iOS) or the gallery (Android): clips, recordings,
/// exports and snapshots (2026-10-17). Behind an interface: tests record
/// what was saved, and desktop test runs have no gallery.
abstract interface class GallerySaver {
  /// A video: the cached download, or the bundled demo video.
  Future<SaveOutcome> saveVideo(ClipSource source, {required String name});

  /// A JPEG (a snapshot).
  Future<SaveOutcome> saveImage(Uint8List jpeg, {required String name});

  /// The app's page in the phone's Settings (after a [SaveOutcome.denied]).
  Future<void> openSettings();
}

/// The real one, over `gal` (pub.dev, BSD-3-Clause). It asks for access
/// the first time (iOS "Add to Photos"; Android 10 and older, storage).
class GalGallerySaver implements GallerySaver {
  GalGallerySaver({AssetBundle? bundle, this.tempDir = getTemporaryDirectory})
    : _bundle = bundle ?? rootBundle;

  final AssetBundle _bundle;
  final Future<Directory> Function() tempDir;

  Future<SaveOutcome?> _access() async {
    if (await Gal.hasAccess()) return null;
    return await Gal.requestAccess() ? null : SaveOutcome.denied;
  }

  static SaveOutcome _outcome(GalException e) => switch (e.type) {
    GalExceptionType.accessDenied => SaveOutcome.denied,
    GalExceptionType.notEnoughSpace => SaveOutcome.noSpace,
    GalExceptionType.notSupportedFormat => SaveOutcome.unsupported,
    GalExceptionType.unexpected => SaveOutcome.failed,
  };

  Future<SaveOutcome> _save(Future<void> Function() put) async {
    try {
      if (await _access() case final refused?) return refused;
      await put();
      return SaveOutcome.saved;
    } on GalException catch (e) {
      Log.w('gallery', 'saving: ${e.type.code}');
      return _outcome(e);
    } on Object catch (e) {
      Log.w('gallery', 'saving: $e');
      return SaveOutcome.failed;
    }
  }

  @override
  Future<SaveOutcome> saveVideo(ClipSource source, {required String name}) =>
      _save(() async {
        switch (source) {
          case ClipFile(:final path):
            await Gal.putVideo(path);
          case ClipAsset(:final asset):
            // The demo's bundled video, through a file the gallery can read.
            final dir = await tempDir();
            final file = File('${dir.path}/$name');
            await file.writeAsBytes(
              (await _bundle.load(asset)).buffer.asUint8List(),
              flush: true,
            );
            try {
              await Gal.putVideo(file.path);
            } finally {
              if (file.existsSync()) file.deleteSync();
            }
        }
      });

  @override
  Future<SaveOutcome> saveImage(Uint8List jpeg, {required String name}) =>
      _save(
        () => Gal.putImageBytes(
          jpeg,
          // gal adds the extension.
          name: name.endsWith('.jpg')
              ? name.substring(0, name.length - 4)
              : name,
        ),
      );

  @override
  Future<void> openSettings() async {
    await openAppSettings();
  }
}

/// Computers (ADR 0109): the system's "Save as" dialog (file_selector),
/// then the file where the person chose. Nothing to ask access for.
class FileGallerySaver implements GallerySaver {
  FileGallerySaver({
    AssetBundle? bundle,
    Future<String?> Function(String name, String label, String ext)? pickPath,
  }) : _bundle = bundle ?? rootBundle,
       _pickPath = pickPath ?? _systemSaveAs;

  final AssetBundle _bundle;
  final Future<String?> Function(String name, String label, String ext)
  _pickPath;

  static Future<String?> _systemSaveAs(
    String name,
    String label,
    String ext,
  ) async => (await getSaveLocation(
    suggestedName: name,
    acceptedTypeGroups: [
      XTypeGroup(label: label, extensions: [ext]),
    ],
  ))?.path;

  Future<SaveOutcome> _save(
    String name,
    String label,
    String ext,
    Future<void> Function(File to) write,
  ) async {
    try {
      final path = await _pickPath(name, label, ext);
      if (path == null) return SaveOutcome.cancelled;
      await write(File(path));
      return SaveOutcome.saved;
    } on FileSystemException catch (e) {
      Log.w('gallery', 'saving: ${e.osError?.errorCode}');
      // ENOSPC (Linux, macOS) or ERROR_DISK_FULL (Windows).
      final code = e.osError?.errorCode;
      return code == 28 || code == 112
          ? SaveOutcome.noSpace
          : SaveOutcome.failed;
    } on Object catch (e) {
      Log.w('gallery', 'saving: $e');
      return SaveOutcome.failed;
    }
  }

  @override
  Future<SaveOutcome> saveVideo(ClipSource source, {required String name}) =>
      _save(name, 'MP4', 'mp4', (to) async {
        switch (source) {
          case ClipFile(:final path):
            await File(path).copy(to.path);
          case ClipAsset(:final asset):
            await to.writeAsBytes(
              (await _bundle.load(asset)).buffer.asUint8List(),
              flush: true,
            );
        }
      });

  @override
  Future<SaveOutcome> saveImage(Uint8List jpeg, {required String name}) =>
      _save(
        name.endsWith('.jpg') ? name : '$name.jpg',
        'JPEG',
        'jpg',
        (to) => to.writeAsBytes(jpeg, flush: true),
      );

  /// Nothing to give back: a computer never asked.
  @override
  Future<void> openSettings() async {}
}

/// No gallery (host test runs).
class UnavailableGallerySaver implements GallerySaver {
  const UnavailableGallerySaver();

  @override
  Future<SaveOutcome> saveVideo(ClipSource source, {required String name}) =>
      Future.value(SaveOutcome.unsupported);

  @override
  Future<SaveOutcome> saveImage(Uint8List jpeg, {required String name}) =>
      Future.value(SaveOutcome.unsupported);

  @override
  Future<void> openSettings() async {}
}

/// Tests: remembers what was saved and answers [outcome].
class RecordingGallerySaver implements GallerySaver {
  RecordingGallerySaver({this.outcome = SaveOutcome.saved});

  SaveOutcome outcome;
  final List<String> saved = [];
  int settingsOpened = 0;

  @override
  Future<SaveOutcome> saveVideo(ClipSource source, {required String name}) {
    if (outcome == SaveOutcome.saved) saved.add(name);
    return Future.value(outcome);
  }

  @override
  Future<SaveOutcome> saveImage(Uint8List jpeg, {required String name}) {
    if (outcome == SaveOutcome.saved) saved.add(name);
    return Future.value(outcome);
  }

  @override
  Future<void> openSettings() async => settingsOpened++;
}
