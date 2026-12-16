import 'dart:io';

/// Large videos (a long manual recording, an export) come in parts: the
/// remote tunnel holds at most 64 MiB of one answer (contracts/signaling.md),
/// so a file over [partThreshold] is fetched [partBytes] at a time with
/// `Range` (on the home network too: one way for both).
const int partThreshold = 48 * 1024 * 1024;
const int partBytes = 32 * 1024 * 1024;

/// The `Range` header values for a file of [size] bytes: `bytes=a-b`, both
/// ends included.
List<String> byteRanges(int size, {int part = partBytes}) => [
  for (var start = 0; start < size; start += part)
    'bytes=$start-${(start + part < size ? start + part : size) - 1}',
];

/// One part's answer: its status and body.
typedef PartAnswer = ({int status, List<int> bytes});

/// Fetches [size] bytes into [file] part by part with [fetch] (given each
/// `Range`). A `200` instead of `206` means the server sent everything at
/// once (it ignores `Range`): that body is the file. Throws
/// [HttpException] when a part is short or the status is neither.
Future<void> downloadInParts({
  required File file,
  required int size,
  required Future<PartAnswer> Function(String range) fetch,
  void Function(int received, int total)? onProgress,
  int part = partBytes,
}) async {
  final sink = file.openWrite();
  var received = 0;
  try {
    for (final range in byteRanges(size, part: part)) {
      final answer = await fetch(range);
      if (answer.status == 200) {
        // Everything, from the start: what came before is replaced.
        await sink.close();
        await file.writeAsBytes(answer.bytes, flush: true);
        onProgress?.call(answer.bytes.length, answer.bytes.length);
        return;
      }
      final want = _length(range);
      if (answer.status != 206 || answer.bytes.length != want) {
        throw HttpException(
          'part $range: ${answer.status}, ${answer.bytes.length} bytes',
        );
      }
      sink.add(answer.bytes);
      received += answer.bytes.length;
      onProgress?.call(received, size);
    }
    await sink.flush();
  } finally {
    await sink.close();
  }
}

int _length(String range) {
  final ends = range.substring('bytes='.length).split('-');
  return int.parse(ends[1]) - int.parse(ends[0]) + 1;
}
