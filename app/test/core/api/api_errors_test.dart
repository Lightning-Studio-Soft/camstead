import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

DioException _bad(Object? data, int status) {
  final options = RequestOptions(path: '/v1/cameras/c/snapshot');
  return DioException(
    requestOptions: options,
    type: DioExceptionType.badResponse,
    response: Response<Object?>(
      requestOptions: options,
      statusCode: status,
      data: data,
    ),
  );
}

void main() {
  const body = {
    'error': {'code': 'privacy', 'message': 'camera is in privacy mode'},
  };

  test('a JSON error body keeps its code', () {
    final f = failureFromDio(_bad(body, 409));
    expect((f.code, f.status), ('privacy', 409));
  });

  test('byte endpoints get the same error body undecoded', () {
    final bytes = Uint8List.fromList(utf8.encode(jsonEncode(body)));
    final f = failureFromDio(_bad(bytes, 409));
    expect(f.code, 'privacy');
    expect(f.message, 'camera is in privacy mode');
  });

  test('choose_channel carries the NVR and its cameras', () {
    final f = failureFromDio(
      _bad({
        'error': {
          'code': 'choose_channel',
          'message': 'NVR has 2 channels; choose which to add',
          'device': {
            'kind': 'nvr',
            'name': 'NVR',
            'model': 'RLN8-410',
            'channels': [
              {
                'channel': 0,
                'name': 'Driveway',
                'online': true,
                'model': null,
                'added': false,
                'capabilities': {'ptz': null, 'snapshot': true},
              },
              {
                'channel': 1,
                'name': 'Channel 2',
                'online': false,
                'model': null,
                'added': false,
                'capabilities': <String, Object?>{},
              },
            ],
          },
        },
      }, 409),
    );
    expect((f.code, f.status), ('choose_channel', 409));
    final device = f.detail! as DeviceChannels;
    expect(device.kind, DeviceKind.nvr);
    expect(device.channels.map((c) => c.addable), [true, false]);
    // Other errors carry nothing extra.
    expect(failureFromDio(_bad(body, 409)).detail, isNull);
  });

  test('bytes that are not an error body fall back on the status', () {
    final f = failureFromDio(_bad(Uint8List.fromList([0xff, 0xd8]), 404));
    expect((f.kind, f.code), (FailureKind.notFound, null));
  });
}
