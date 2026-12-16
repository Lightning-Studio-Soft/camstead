import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/download_parts.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/remote/api_tunnel.dart';
import 'package:flutter_test/flutter_test.dart';

/// Large videos come in `Range` parts (2026-10-17): a long manual
/// recording or an export is over the remote tunnel's 64 MiB bound.
void main() {
  late Directory dir;
  setUp(() => dir = Directory.systemTemp.createTempSync('parts'));
  tearDown(() => dir.deleteSync(recursive: true));

  test('ranges cover the file exactly, both ends included', () {
    expect(byteRanges(10, part: 4), ['bytes=0-3', 'bytes=4-7', 'bytes=8-9']);
    expect(byteRanges(8, part: 4), ['bytes=0-3', 'bytes=4-7']);
    expect(byteRanges(0, part: 4), isEmpty);
    expect(partThreshold, lessThan(ApiTunnel.maxBytes));
    expect(partBytes, lessThan(partThreshold));
  });

  test('parts are fetched in order and joined', () async {
    final body = List<int>.generate(10, (i) => i);
    final asked = <String>[];
    final progress = <int>[];
    final file = File('${dir.path}/v.mp4');
    await downloadInParts(
      file: file,
      size: body.length,
      part: 4,
      onProgress: (received, total) {
        expect(total, 10);
        progress.add(received);
      },
      fetch: (range) async {
        asked.add(range);
        final ends = range.substring(6).split('-').map(int.parse).toList();
        return (status: 206, bytes: body.sublist(ends[0], ends[1] + 1));
      },
    );
    expect(asked, ['bytes=0-3', 'bytes=4-7', 'bytes=8-9']);
    expect(progress, [4, 8, 10]);
    expect(file.readAsBytesSync(), body);
  });

  test('a server that ignores Range sends it all at once', () async {
    final body = List<int>.generate(10, (i) => i);
    var calls = 0;
    final file = File('${dir.path}/v.mp4');
    await downloadInParts(
      file: file,
      size: body.length,
      part: 4,
      fetch: (_) async {
        calls++;
        return (status: 200, bytes: body);
      },
    );
    expect(calls, 1);
    expect(file.readAsBytesSync(), body);
  });

  test('a short or refused part fails the download', () async {
    final file = File('${dir.path}/v.mp4');
    await expectLater(
      downloadInParts(
        file: file,
        size: 10,
        part: 4,
        fetch: (_) async => (status: 206, bytes: [1, 2]),
      ),
      throwsA(isA<HttpException>()),
    );
    await expectLater(
      downloadInParts(
        file: file,
        size: 10,
        part: 4,
        fetch: (_) async => (status: 502, bytes: const <int>[]),
      ),
      throwsA(isA<HttpException>()),
    );
  });

  test("the tunnel frame carries the request's Range", () async {
    final sent = <Json>[];
    final tunnel = ApiTunnel(
      send: (frame) async => sent.add(asJson(jsonDecode(frame))),
    );
    final answer = tunnel.request(
      'GET',
      '/v1/exports/e1/video',
      null,
      range: 'bytes=0-33554431',
    );
    final plain = tunnel.request('GET', '/v1/cameras', null);
    await Future<void>.delayed(Duration.zero);
    expect(sent.first['range'], 'bytes=0-33554431');
    // Without one, the frame is as before (older hubs, the fixture).
    expect(sent.last.containsKey('range'), isFalse);
    tunnel
      ..receive(
        jsonEncode({
          'id': 1,
          'status': 206,
          'contentType': 'video/mp4',
          'part': 0,
          'parts': 1,
          'data': base64Encode([1, 2, 3]),
        }),
      )
      ..close();
    expect((await answer).statusCode, 206);
    await expectLater(plain, throwsA(anything));
  });
}
