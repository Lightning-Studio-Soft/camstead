import 'dart:async';

import 'package:camstead/core/network/network_watch.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:connectivity_plus/connectivity_plus.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

/// What the system says, by hand.
class FakeNetworkSource implements NetworkSource {
  FakeNetworkSource([this.now = PhoneNetwork.wifi]);

  PhoneNetwork now;
  final _changes = StreamController<PhoneNetwork>.broadcast();

  void report(PhoneNetwork n) {
    now = n;
    _changes.add(n);
  }

  @override
  Stream<PhoneNetwork> get changes => _changes.stream;

  @override
  Future<PhoneNetwork> current() async => now;
}

/// The phone's network as it settles (ADR 0048): one change for a burst,
/// none for repeats, the app coming back counted too. Timers only, on a
/// fake clock.
void main() {
  late FakeNetworkSource source;
  late NetworkWatch watch;
  late List<NetworkChange> said;

  void startIn(FakeAsync async, {PhoneNetwork at = PhoneNetwork.wifi}) {
    source = FakeNetworkSource(at);
    watch = NetworkWatch(source: source);
    said = [];
    watch.changes.listen(said.add);
    unawaited(watch.start());
    async.flushMicrotasks();
  }

  test('what the system reports maps to what matters here', () {
    expect(
      PhoneNetwork.from([ConnectivityResult.mobile, ConnectivityResult.wifi]),
      PhoneNetwork.wifi,
    );
    expect(
      PhoneNetwork.from([ConnectivityResult.vpn, ConnectivityResult.mobile]),
      PhoneNetwork.mobile,
    );
    expect(
      PhoneNetwork.from([ConnectivityResult.ethernet]),
      PhoneNetwork.wired,
    );
    expect(PhoneNetwork.from([ConnectivityResult.none]), PhoneNetwork.none);
    expect(PhoneNetwork.from(const []), PhoneNetwork.none);
    expect(PhoneNetwork.from([ConnectivityResult.vpn]), PhoneNetwork.other);
    expect(PhoneNetwork.mobile.offHomeNetwork, isTrue);
    expect(PhoneNetwork.none.offHomeNetwork, isTrue);
    expect(PhoneNetwork.wifi.offHomeNetwork, isFalse);
    expect(PhoneNetwork.other.offHomeNetwork, isFalse);
  });

  test('the first report is what it is, not a change', () {
    fakeAsync((async) {
      startIn(async, at: PhoneNetwork.mobile);
      source.report(PhoneNetwork.mobile);
      async.elapse(const Duration(seconds: 5));
      expect(said, isEmpty);
      expect(watch.network.value, PhoneNetwork.mobile);
    });
  });

  test('a burst of reports is one change, said once it settles', () {
    fakeAsync((async) {
      startIn(async, at: PhoneNetwork.mobile);
      source.report(PhoneNetwork.none);
      async.elapse(const Duration(milliseconds: 300));
      source.report(PhoneNetwork.wifi);
      async.elapse(const Duration(milliseconds: 600));
      expect(said, isEmpty, reason: 'still settling');
      expect(watch.network.value, PhoneNetwork.mobile);
      async.elapse(const Duration(milliseconds: 200));
      expect(said, [
        const NetworkChange(from: PhoneNetwork.mobile, to: PhoneNetwork.wifi),
      ]);
      expect(said.single.reconnects, isTrue);
      expect(watch.network.value, PhoneNetwork.wifi);
    });
  });

  test('Wi-Fi gone and back within the window still counts', () {
    fakeAsync((async) {
      startIn(async);
      source.report(PhoneNetwork.none);
      async.elapse(const Duration(milliseconds: 200));
      source.report(PhoneNetwork.wifi);
      async.elapse(const Duration(seconds: 1));
      expect(said, [
        const NetworkChange(from: PhoneNetwork.wifi, to: PhoneNetwork.wifi),
      ]);
    });
  });

  test('the same network reported again is nothing', () {
    fakeAsync((async) {
      startIn(async);
      source
        ..report(PhoneNetwork.wifi)
        ..report(PhoneNetwork.wifi);
      async.elapse(const Duration(seconds: 2));
      expect(said, isEmpty);
    });
  });

  test('a network that keeps flapping is said within 3 s anyway', () {
    fakeAsync((async) {
      startIn(async);
      for (var i = 0; i < 10; i++) {
        source.report(i.isEven ? PhoneNetwork.none : PhoneNetwork.mobile);
        async.elapse(const Duration(milliseconds: 400));
      }
      expect(said, hasLength(1));
      expect(said.first.from, PhoneNetwork.wifi);
      expect(said.first.resumed, isFalse);
    });
  });

  test('losing the network is said, with nothing to reconnect to', () {
    fakeAsync((async) {
      startIn(async);
      source.report(PhoneNetwork.none);
      async.elapse(const Duration(seconds: 1));
      expect(said.single.to, PhoneNetwork.none);
      expect(said.single.reconnects, isFalse);
    });
  });

  test('the app back in front is said too, on the same network', () {
    fakeAsync((async) {
      startIn(async);
      watch.resumed();
      async.elapse(const Duration(seconds: 1));
      expect(said, [
        const NetworkChange(
          from: PhoneNetwork.wifi,
          to: PhoneNetwork.wifi,
          resumed: true,
        ),
      ]);
      // Back in front on another network: a change, not just a return.
      watch.resumed();
      source.report(PhoneNetwork.mobile);
      async.elapse(const Duration(seconds: 1));
      expect(said.last.resumed, isFalse);
      expect(said.last.to, PhoneNetwork.mobile);
    });
  });
}
