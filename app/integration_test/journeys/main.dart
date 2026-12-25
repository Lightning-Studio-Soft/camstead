import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'comeback.dart';
import 'fakes.dart';
import 'history.dart';
import 'journey.dart';
import 'money.dart';
import 'setup.dart';
import 'sweep.dart';
import 'terms.dart';
import 'walk.dart';
import 'world.dart';

/// Whole-app journeys (`make journeys`, docs/qa/USER_FLOWS.md): the real app
/// wiring against a real hub process and the local cloud. One process runs
/// one journey, named by JOURNEY; without it the list is printed
/// (tool/journeys.sh reads it).
final List<Journey> journeys = [
  ...setupJourneys,
  ...moneyJourneys,
  ...historyJourneys,
  ...sweepJourneys,
  ...termsJourneys,
  ...comebackJourneys,
];

void main() {
  final id = Run.journey;
  if (id.isEmpty) {
    for (final j in journeys) {
      stdout.writeln('JOURNEY ${j.id} ${j.hubInside ? 'alone' : 'any'}');
    }
    exit(0);
  }
  final j = journeys.firstWhere((j) => j.id == id);
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets(
    j.id,
    timeout: Timeout(Duration(minutes: j.minutes + 1)),
    (tester) => _run(tester, j),
  );
}

Future<void> _run(WidgetTester tester, Journey j) async {
  final world = World();
  final walk = Walk(tester, world);
  if (j.hubInside) walk.caps = const PhoneCaps(hubInside: true);
  // Every exception the app throws fails the journey, whoever caught it.
  final thrown = walk.thrown;
  FlutterError.onError = (d) {
    thrown.add('${d.exceptionAsString()}\n  at ${walk.location}');
    debugPrint('EXCEPTION ${d.exceptionAsString()}\n${d.stack}');
  };
  String? failure;
  final done = Completer<void>();
  // In the test's own zone, which hands an uncaught error to
  // FlutterError.onError above. Never a runZonedGuarded here: an error
  // doesn't cross error zones, so a future the app shares (a remote session
  // being opened) between the journey's ask and a frame's would be reported
  // uncaught though both await it, and one of them would wait forever.
  unawaited(() async {
    try {
      await j.body(walk);
      walk.step('end');
    } on Object catch (e, s) {
      failure = '$e';
      debugPrint('$s');
    }
    if (!done.isCompleted) done.complete();
  }());
  await done.future.timeout(
    Duration(minutes: j.minutes),
    onTimeout: () => failure =
        'still going after ${j.minutes} minutes\n'
        '  step: ${walk.currentStep}\n  at: ${walk.location}',
  );
  if (failure == null && walk.asksWithoutWay.isNotEmpty) {
    failure =
        'a toast asks for something and gives no way to do it: '
        '${walk.asksWithoutWay.toSet().join(' | ')}';
  }
  if (failure == null && thrown.isNotEmpty) {
    failure = 'the app threw: ${thrown.toSet().take(3).join('\n')}';
  }
  if (failure != null) {
    try {
      await failureShot(tester);
    } on Object catch (e) {
      debugPrint('no screenshot: $e');
    }
  }
  await world.stop();
  await _report(j, failure);
}

/// The result, for tool/journeys.sh, then the process ends: nothing after a
/// journey can change it.
Future<void> _report(Journey j, String? failure) async {
  final known = j.known;
  final String verdict;
  if (known == null) {
    verdict = failure == null ? 'ok' : 'FAIL';
  } else if (failure == null) {
    verdict = 'FIXED';
  } else {
    verdict = failure.contains(known.reason) ? 'known' : 'FAIL';
  }
  File('${Run.dir}/result.txt').writeAsStringSync(
    '$verdict\n'
    '${verdict == 'FIXED' ? 'passes now: take its KnownBug mark off (${known!.what})' : ''}'
    '${verdict == 'known' ? '${known!.what}\n' : ''}'
    '${failure ?? ''}\n',
  );
  stdout.writeln('RESULT $verdict ${failure ?? ''}');
  await stdout.flush();
  exit(verdict == 'ok' || verdict == 'known' ? 0 : 1);
}
