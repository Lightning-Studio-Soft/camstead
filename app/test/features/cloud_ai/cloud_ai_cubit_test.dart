import 'package:camstead/core/api/dto/hub_dto.dart' show HubRole;
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/ask_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

const _hub = 'hub-1';
final _clock = Clock.fixed(DateTime.utc(2026, 12, 4, 15));

CloudAiCubit _cubit(
  FakeAiCloud cloud, {
  bool owner = true,
  FakeHubRepository? hub,
}) => CloudAiCubit(
  hubId: _hub,
  cloud: cloud,
  clock: _clock,
  owner: owner,
  hub: hub,
);

FakeHubRepository _hubRepo({bool? on = false, HubRole role = HubRole.owner}) =>
    FakeHubRepository(clock: _clock, role: role)..cloudAiOn = on;

void main() {
  test('on for the home: the summary and the captions load', () async {
    final cloud = FakeAiCloud()
      ..seed(
        _hub,
        captions: {'e1': 'A person at the door.'},
        summary: const AiSummary(
          day: '2026-12-04',
          state: SummaryState.ready,
          text: 'A quiet day.',
          events: 3,
        ),
      );
    final cubit = _cubit(cloud);
    await cubit.load();
    expect(cubit.state.active, isTrue);
    expect(cubit.state.summary!.text, 'A quiet day.');
    expect(cubit.state.captions['e1']!.text, 'A person at the door.');
  });

  test('off, no plan, offline and signed out', () async {
    final off = _cubit(FakeAiCloud()..seed(_hub, enabled: false));
    await off.load();
    expect(off.state.active, isFalse);
    expect(off.state.entitled, isTrue);
    expect(off.state.summary, isNull);

    final noPlan = _cubit(FakeAiCloud(entitled: false));
    await noPlan.load();
    expect(noPlan.state.entitled, isFalse);

    // The cloud doesn't offer it (no key, `ai/enabled` off): a calm "Not
    // available", not the offline line (2026-12-05).
    final notOffered = _cubit(FakeAiCloud(available: false));
    await notOffered.load();
    expect(notOffered.state.notOffered, isTrue);
    expect(notOffered.state.unavailable, isFalse);
    expect(notOffered.state.active, isFalse);

    final offline = _cubit(
      FakeAiCloud()..failNext = const AppFailure(FailureKind.offline),
    );
    await offline.load();
    expect(offline.state.unavailable, isTrue);
    expect(offline.state.notOffered, isFalse);

    final signedOut = _cubit(
      FakeAiCloud()
        ..failNext = const AppFailure(
          FailureKind.unknown,
          code: AiErrors.signedOut,
        ),
    );
    await signedOut.load();
    expect(signedOut.state.signedOut, isTrue);
    expect(signedOut.state.unavailable, isFalse);
  });

  test('the owner switches; others can’t; no plan says so', () async {
    final cloud = FakeAiCloud()..seed(_hub, enabled: false);
    final cubit = _cubit(cloud);
    await cubit.load();
    await cubit.setEnabled(on: true);
    await cubit.confirmEnable();
    expect(cubit.state.enabled, isTrue);
    expect(cloud.homes[_hub], isTrue);

    final member = _cubit(cloud, owner: false);
    await member.load();
    await member.setEnabled(on: false);
    await member.confirmEnable();
    expect(cloud.homes[_hub], isTrue);

    final unpaid = FakeAiCloud(entitled: false);
    final c = _cubit(unpaid);
    await c.load();
    await c.setEnabled(on: true);
    await c.confirmEnable();
    expect(c.state.effect, CloudAiEffect.planRequired);
    expect(c.state.enabled, isFalse);
  });

  // App Store guideline 5.1.2(i): the consent sheet names Anthropic first.
  test('turning on asks for consent and sends nothing until then', () async {
    final cloud = FakeAiCloud()..seed(_hub, enabled: false);
    final cubit = _cubit(cloud);
    await cubit.load();
    final before = cubit.state.effectId;
    await cubit.setEnabled(on: true);
    expect(cubit.state.effect, CloudAiEffect.askConsent);
    expect(cubit.state.effectId, before + 1);
    expect(cubit.state.enabled, isFalse);
    expect(cubit.state.busy, isFalse);
    expect(cloud.homes[_hub], isFalse, reason: 'nothing sent before Turn on');

    await cubit.confirmEnable();
    expect(cubit.state.enabled, isTrue);
    expect(cloud.homes[_hub], isTrue);

    // Off needs no consent: it goes at once.
    await cubit.setEnabled(on: false);
    expect(cubit.state.effect, isNot(CloudAiEffect.askConsent));
    expect(cubit.state.enabled, isFalse);
    expect(cloud.homes[_hub], isFalse);
  });

  // The hub decides (2026-12-10): the switch turns the hub's own yes on and
  // off with the cloud's.
  test("the owner's switch turns the hub's yes on and off too", () async {
    final cloud = FakeAiCloud()..seed(_hub, enabled: false);
    final hub = _hubRepo();
    final cubit = _cubit(cloud, hub: hub);
    await cubit.load();
    expect(cubit.state.hubSwitch, HubAiSwitch.off);
    expect(cubit.state.enabled, isFalse);
    await cubit.setEnabled(on: true);
    expect(hub.cloudAiWrites, isEmpty, reason: 'nothing before consent');
    await cubit.confirmEnable();
    expect((cloud.homes[_hub], hub.cloudAiOn), (true, true));
    expect(cubit.state.hubSwitch, HubAiSwitch.on);
    expect(cubit.state.enabled, isTrue);

    await cubit.setEnabled(on: false);
    expect((cloud.homes[_hub], hub.cloudAiOn), (false, false));
    expect(cubit.state.enabled, isFalse);
    expect(hub.cloudAiWrites, [true, false]);
  });

  // Owners who turned Cloud AI on before the hub had its switch: the cloud
  // says on, the updated hub says off. The switch reads off with a line
  // saying so, past captions stay, and turning it on again asks consent.
  test('on in the cloud, off on the hub: paused until turned on', () async {
    final cloud = FakeAiCloud()
      ..seed(_hub, captions: {'e1': 'A person at the door.'});
    final hub = _hubRepo();
    final cubit = _cubit(cloud, hub: hub);
    await cubit.load();
    expect(cubit.state.cloudEnabled, isTrue);
    expect(cubit.state.enabled, isFalse);
    expect(cubit.state.pausedOnHub, isTrue);
    expect(cubit.state.captions['e1']!.text, 'A person at the door.');

    await cubit.setEnabled(on: true);
    expect(cubit.state.effect, CloudAiEffect.askConsent);
    await cubit.confirmEnable();
    expect(hub.cloudAiOn, isTrue);
    expect(cubit.state.pausedOnHub, isFalse);
    expect(cubit.state.enabled, isTrue);
  });

  test('an older hub follows the cloud and is never written', () async {
    final cloud = FakeAiCloud()..seed(_hub, enabled: false);
    final hub = _hubRepo(on: null);
    final cubit = _cubit(cloud, hub: hub);
    await cubit.load();
    expect(cubit.state.hubSwitch, HubAiSwitch.older);
    await cubit.setEnabled(on: true);
    await cubit.confirmEnable();
    expect(cubit.state.enabled, isTrue);
    expect(cubit.state.effect, isNull);
    await cubit.setEnabled(on: false);
    expect(cubit.state.enabled, isFalse);
    expect(hub.cloudAiWrites, isEmpty);
  });

  test('a hub that refuses the switch keeps it off and says so', () async {
    final cloud = FakeAiCloud()..seed(_hub, enabled: false);
    // The hub doesn't see this phone as its owner.
    final hub = _hubRepo(role: HubRole.member);
    final cubit = _cubit(cloud, hub: hub);
    await cubit.load();
    final failures = <AppFailure?>[];
    final sub = cubit.stream
        .where((s) => s.effect == CloudAiEffect.failed)
        .listen((s) => failures.add(s.effectFailure));
    await cubit.setEnabled(on: true);
    await cubit.confirmEnable();
    await sub.cancel();
    expect(failures.map((f) => f?.kind), [FailureKind.forbidden]);
    expect(cubit.state.hubSwitch, HubAiSwitch.off);
    expect(cubit.state.enabled, isFalse);
    expect(hub.cloudAiOn, isFalse);
  });

  test('Ask keeps the conversation and counts down', () async {
    final cloud = FakeAiCloud(answers: const ['A box at 15:42.']);
    final ask = AskCubit(cloud: cloud, hubId: _hub);
    await ask.ask('  ');
    expect(cloud.asked, isEmpty);
    await ask.ask('Was anything delivered?');
    expect(ask.state.turns, const [
      ChatTurn(ChatRole.user, 'Was anything delivered?'),
      ChatTurn(ChatRole.assistant, 'A box at 15:42.'),
    ]);
    expect(ask.state.questionsLeft, FakeAiCloud.questionCap - 1);

    cloud.questions = FakeAiCloud.questionCap;
    await ask.ask('And yesterday?');
    expect(ask.state.limitReached, isTrue);
    expect(ask.state.turns.length, 2, reason: 'the unanswered one goes');
  });
}
