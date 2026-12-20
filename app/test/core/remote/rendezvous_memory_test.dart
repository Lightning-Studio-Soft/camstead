import 'package:camstead/core/remote/rendezvous_memory.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// Where a helper's rendezvous is, kept between launches (ADR 0125).
void main() {
  const helper = 'https://helper.test';
  final key = LocalPrefs.rendezvous(helper);
  late int asked;
  late ({bool answered, Uri? named}) says;

  Future<(RendezvousMemory, LocalPrefs)> launch([String? kept]) async {
    SharedPreferences.setMockInitialValues({key: ?kept});
    final prefs = await LocalPrefs.open();
    final memory = RendezvousMemory(
      prefs,
      ask: (_) async {
        asked++;
        return says;
      },
    );
    return (memory, prefs);
  }

  setUp(() {
    asked = 0;
    says = (answered: true, named: Uri.parse('wss://new.test/?role=device'));
  });

  test('the first time it asks, and keeps the answer', () async {
    final (memory, prefs) = await launch();
    expect('${await memory.resolve(helper)}', 'wss://new.test/?role=device');
    expect(prefs.getString(key), 'wss://new.test/?role=device');
  });

  test('kept: used without waiting, asked for again behind it', () async {
    final (memory, prefs) = await launch('wss://old.test/?role=device');
    expect('${await memory.resolve(helper)}', 'wss://old.test/?role=device');
    await pumpEventQueue();
    expect(asked, 1);
    expect(prefs.getString(key), 'wss://new.test/?role=device');
    expect('${await memory.resolve(helper)}', 'wss://new.test/?role=device');
    expect(asked, 1, reason: 'once a launch');
  });

  test("the helper can't be asked: the kept one stays", () async {
    says = (answered: false, named: null);
    final (memory, prefs) = await launch('wss://old.test/?role=device');
    await memory.resolve(helper);
    await pumpEventQueue();
    expect(prefs.getString(key), 'wss://old.test/?role=device');
    expect('${await memory.rediscover(helper)}', 'wss://old.test/?role=device');
  });

  test('the helper names none any more: its own path, nothing kept', () async {
    says = (answered: true, named: null);
    final (memory, prefs) = await launch('wss://old.test/?role=device');
    expect(
      '${await memory.rediscover(helper)}',
      'wss://helper.test/v1/device?role=device',
    );
    expect(prefs.getString(key), isNull);
  });

  test("a kept value that isn't a secure WebSocket is ignored", () async {
    for (final bad in ['https://x.test', 'ws://plain.test', 'nonsense', '']) {
      final (memory, _) = await launch(bad);
      expect(
        '${await memory.resolve(helper)}',
        'wss://new.test/?role=device',
        reason: bad,
      );
    }
  });
}
