import 'dart:convert';
import 'dart:io';

import 'package:camstead/features/cloud_ai/data/cloud_ai_repository.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../account/account_fakes.dart';

Object? _fixture(String name) =>
    jsonDecode(File('../contracts/fixtures/ai/$name').readAsStringSync());

const _hub = '0192f3a4-5b6c-7d8e-9f00-112233445566';
const _event = '0192f3a4-0000-7000-8000-00000000e001';

void main() {
  late FakeCloud cloud;
  late FakeAccountRepository account;
  late CloudAiRepository repo;

  setUp(() {
    cloud = FakeCloud((r) => (200, _fixture('status.json')));
    account = FakeAccountRepository()..stored = sam;
    repo = CloudAiRepository(
      dio: Dio(BaseOptions(baseUrl: 'https://cloud.test'))
        ..httpClientAdapter = cloud,
      account: account,
    );
  });

  test('reads the status, each home and today’s use', () async {
    final s = (await repo.status()).valueOrNull!;
    expect(s.entitled, isTrue);
    expect(s.available, isTrue);
    expect(s.enabledFor(_hub), isTrue);
    expect(s.enabledFor('other'), isFalse);
    expect(s.usage!.describedCap, 500);
    expect(s.usage!.questionsLeft, 48);
    expect(cloud.requests.single.path, '/v1/ai');
  });

  test('switches a home with its UTC offset', () async {
    cloud.handler = (r) => (200, {'hubId': _hub, ..._map('home_update.json')});
    final h = (await repo.setHome(
      _hub,
      enabled: true,
      utcOffsetMinutes: 60,
    )).valueOrNull!;
    expect(h.enabled, isTrue);
    final r = cloud.requests.single;
    expect(r.method, 'PUT');
    expect(r.path, '/v1/ai/homes/$_hub');
    expect(r.data, _map('home_update.json'));
  });

  test('captions by event, the summary and its empty state', () async {
    cloud.handler = (r) => (200, _fixture('captions.json'));
    final c = (await repo.captions(
      _hub,
      since: DateTime.utc(2026, 11, 27),
    )).valueOrNull!;
    expect(c[_event]!.source, CaptionSource.cloud);
    expect(c[_event]!.text, startsWith('A person in a dark jacket'));
    expect(cloud.requests.last.queryParameters, {
      'hubId': _hub,
      'since': '2026-11-27T00:00:00.000Z',
    });

    cloud.handler = (r) => (200, _fixture('summary.json'));
    final s = (await repo.summary(_hub)).valueOrNull!;
    expect(s.state, SummaryState.ready);
    expect(s.events, 14);
    expect(cloud.requests.last.queryParameters, {'hubId': _hub});

    cloud.handler = (r) => (200, _fixture('summary_none.json'));
    final none = (await repo.summary(_hub, day: '2026-12-04')).valueOrNull!;
    expect(none.state, SummaryState.none);
    expect(none.text, isNull);
  });

  test('asks with the conversation the contract takes', () async {
    cloud.handler = (r) => (200, _fixture('chat_answer.json'));
    final request = _map('chat_request.json');
    final a = (await repo.ask(
      hubId: _hub,
      question: request['question'] as String,
      history: const [
        ChatTurn(ChatRole.user, 'Who came by this morning?'),
        ChatTurn(
          ChatRole.assistant,
          'Nobody came to the door this morning; only cats in the garden.',
        ),
      ],
    )).valueOrNull!;
    expect(a.questionsLeft, 47);
    expect(a.eventIds, [_event]);
    expect(cloud.requests.single.data, request);
  });

  test('errors keep their code; signed out sends nothing', () async {
    cloud.handler = (r) => (
      403,
      {
        'error': {'code': 'plan_required', 'message': 'no ai'},
      },
    );
    final r = await repo.setHome(_hub, enabled: true, utcOffsetMinutes: 0);
    expect(r.failureOrNull!.code, AiErrors.planRequired);

    account.stored = null;
    final before = cloud.requests.length;
    expect((await repo.status()).failureOrNull!.code, AiErrors.signedOut);
    expect(cloud.requests.length, before);
  });

  test('the cloud caption wins over the hub’s', () {
    const hub = EventCaption(text: 'Person', source: CaptionSource.hub);
    const cloud = EventCaption(
      text: 'A courier leaves a box.',
      source: CaptionSource.cloud,
    );
    expect(pickCaption(cloud: cloud, hub: hub), 'A courier leaves a box.');
    expect(pickCaption(hub: hub), 'Person');
    expect(pickCaption(), isNull);
    expect(
      pickCaption(
        cloud: const EventCaption(text: ' ', source: CaptionSource.cloud),
      ),
      isNull,
    );
  });

  test('history sent: the last six turns, from a question, cut long', () {
    final turns = [
      for (var i = 0; i < 9; i++)
        ChatTurn(
          i.isEven ? ChatRole.user : ChatRole.assistant,
          i == 8 ? 'x' * 2500 : '$i',
        ),
    ];
    final sent = historyToSend(turns);
    expect(sent.first.role, ChatRole.user);
    expect(sent.length, 5);
    expect(sent.last.text.length, maxTurnChars);
  });
}

Map<String, dynamic> _map(String name) =>
    (_fixture(name)! as Map).cast<String, dynamic>();
