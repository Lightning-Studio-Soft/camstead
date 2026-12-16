import 'package:camstead/core/logging/log.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('secrets never reach a log line', () {
    expect(
      Log.redact('Authorization: Bearer abc.DEF-123'),
      'Authorization: Bearer ***',
    );
    expect(Log.redact('{"token":"A1b2C3","x":1}'), '{"token":"***","x":1}');
    expect(
      Log.redact('password=hunter2&user=admin'),
      'password=***&user=admin',
    );
    expect(
      Log.redact('camstead://pair?v=1&h=x&c=SECRETCODE&fp=y'),
      'camstead://pair?v=1&h=x&c=***&fp=y',
    );
    expect(
      Log.redact('subprotocol camstead.bearer.tok123'),
      'subprotocol camstead.bearer.***',
    );
    expect(
      Log.redact('rtsp://admin:s3cret!@192.168.1.50:554/stream1'),
      'rtsp://admin:***@192.168.1.50:554/stream1',
    );
    expect(
      Log.redact('snap?usr=admin&pwd=hunter2&key=api_999'),
      'snap?usr=admin&pwd=***&key=***',
    );
    expect(
      Log.redact('camera Living Room offline'),
      'camera Living Room offline',
    );
  });
}
