import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cloud_recording/data/fake_recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_purchases.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/email/presentation/cubit/camera_email_cubit.dart';
import 'package:camstead/features/email/presentation/cubit/hub_email_cubit.dart';
import 'package:camstead/features/email/presentation/screens/week_editor_screen.dart';
import 'package:camstead/features/ftp/presentation/cubit/camera_ftp_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// A hub whose write answer is lost: the write reached the camera.
class LostEmailHub extends FakeHubRepository {
  LostEmailHub() : super(clock: testClock, bundle: DiskBundle());
  int writes = 0;

  @override
  Future<Result<CameraEmail>> setCameraEmail(
    String cameraId,
    CameraEmailPatch patch,
  ) async {
    writes++;
    await super.setCameraEmail(cameraId, patch);
    return const Err(AppFailure(FailureKind.offline));
  }
}

void main() {
  group('CameraEmailCubit', () {
    blocTest<CameraEmailCubit, CameraEmailState>(
      "loads the camera's own email, masked",
      build: () => CameraEmailCubit(fakeHub(), DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) {
        final e = c.state.email!;
        expect(c.state.loading, isFalse);
        expect(e.masked && e.hasPassword && e.active, isTrue);
        expect(e.recipients, ['m***e@example.com', '', '']);
        expect(e.schedule.map((w) => w.trigger), [
          Trigger.motion,
          Trigger.person,
          Trigger.pet,
        ]);
      },
    );

    blocTest<CameraEmailCubit, CameraEmailState>(
      "a camera that can't mail says so",
      build: () => CameraEmailCubit(fakeHub(), DemoHub.doorId),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.unsupported, isTrue),
    );

    test('changes wait for Save, and only what changed goes', () async {
      final hub = fakeHub();
      final c = CameraEmailCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      c
        ..setServer(' smtp.example.org ')
        ..setPassword('new-secret')
        // The masked login handed back changes nothing.
        ..setUsername('ca**ra@example.com')
        ..setRecipient(1, 'family@example.com')
        // The masked address handed back keeps it.
        ..setRecipient(0, 'm***e@example.com')
        ..setInterval(60)
        ..setWeek(AlarmWeek.always(Trigger.pet));
      expect(hub.emailWrites, isEmpty);
      expect(c.state.dirty, isTrue);
      final view = c.state.view!;
      expect(view.server, 'smtp.example.org');
      expect(view.recipients, ['m***e@example.com', 'family@example.com', '']);
      expect(view.schedule.last, AlarmWeek.always(Trigger.pet));
      await c.save();
      expect(c.state.effect, DeliveryEffect.saved);
      expect(c.state.dirty, isFalse);
      final sent = hub.emailWrites.single.$2;
      expect(sent.server, 'smtp.example.org');
      expect(sent.password, 'new-secret');
      expect(sent.username, isNull, reason: 'unchanged');
      expect(sent.recipients, [null, 'family@example.com', null]);
      expect(sent.attachment, isNull);
      expect(sent.schedule, [AlarmWeek.always(Trigger.pet)]);
      expect(c.state.email!.hasPassword, isTrue);
    });

    test('a test sends what is saved, after Save', () async {
      final hub = fakeHub();
      final c = CameraEmailCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      c.setTls(on: false);
      await c.test();
      expect(hub.deliveryTests, isEmpty, reason: 'unsaved changes');
      c.discard();
      await c.test();
      expect(hub.deliveryTests, ['email:${DemoHub.livingId}']);
      expect(c.state.effect, DeliveryEffect.testSent);
      hub.testOutcome = const TestOutcome(ok: false, reason: 'login');
      await c.test();
      expect(c.state.effect, DeliveryEffect.testFailed);
      expect(c.state.outcome?.reason, 'login');
    });

    test(
      'a lost answer reloads and keeps the changes, never resends',
      () async {
        final hub = LostEmailHub();
        final c = CameraEmailCubit(hub, DemoHub.livingId);
        addTearDown(c.close);
        await c.load();
        c.setSenderName('Porch');
        await c.save();
        expect(hub.writes, 1);
        expect(c.state.effect, DeliveryEffect.failed);
        // What the camera has now (the write landed), and the change kept on
        // its fresh revision.
        expect(c.state.email!.senderName, 'Porch');
        expect(c.state.edits!.revision, c.state.email!.revision);
        await Future<void>.delayed(const Duration(milliseconds: 20));
        expect(hub.writes, 1, reason: 'not replayed');
      },
    );

    test('a stale revision says it changed elsewhere', () async {
      final hub = fakeHub();
      final other = CameraEmailCubit(hub, DemoHub.livingId);
      final c = CameraEmailCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      addTearDown(other.close);
      await c.load();
      await other.load();
      other.setInterval(30);
      await other.save();
      c.setInterval(1800);
      await c.save();
      expect(c.state.effect, DeliveryEffect.changed);
      expect(c.state.email!.intervalSeconds, 30, reason: 'reloaded');
    });

    blocTest<CameraEmailCubit, CameraEmailState>(
      'an admin reads, never edits',
      build: () =>
          CameraEmailCubit(fakeHub(role: HubRole.admin), DemoHub.livingId),
      act: (c) async {
        await c.load();
        c.setServer('x.example.com');
        await c.save();
      },
      verify: (c) {
        expect(c.canEdit, isFalse);
        expect(c.state.dirty, isFalse);
      },
    );
  });

  group('CameraFtpCubit', () {
    test('sets up uploads to the owner server', () async {
      final hub = fakeHub();
      final c = CameraFtpCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      expect(c.state.ftp!.active, isFalse, reason: 'like a reset camera');
      c
        ..setServer('nas.local')
        ..setEnabled(on: true)
        ..setFolder('/cameras/living/')
        ..setUsername('camera')
        ..setPassword('ftp-secret')
        ..setContent(FtpContent.pictures)
        ..setPictureInterval(10)
        ..setWeek(AlarmWeek.always(Trigger.timer));
      await c.save();
      expect(c.state.effect, DeliveryEffect.saved);
      final sent = hub.ftpWrites.single.$2;
      expect(sent.folder, 'cameras/living', reason: 'no outer slashes');
      expect(
        (sent.server, sent.enabled, sent.content),
        ('nas.local', true, FtpContent.pictures),
      );
      expect(c.state.ftp!.active && c.state.ftp!.hasPassword, isTrue);
      await c.test();
      expect(hub.deliveryTests, ['ftp:${DemoHub.livingId}']);
    });

    test("cloud recording's FTP can't be edited or tested", () async {
      final hub = fakeHub()
        ..useFtpForCloudRecording(DemoHub.livingId, on: true);
      final c = CameraFtpCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      expect(c.state.inUse, isTrue);
      expect(c.canEdit, isFalse);
      c.setServer('nas.local');
      await c.save();
      await c.test();
      expect(hub.ftpWrites, isEmpty);
      expect(hub.deliveryTests, isEmpty);
    });

    test('cloud recording taking it meanwhile is said', () async {
      final hub = fakeHub();
      final c = CameraFtpCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      c.setServer('nas.local');
      hub.useFtpForCloudRecording(DemoHub.livingId, on: true);
      await c.save();
      expect(c.state.failure?.code, 'ftp_in_use');
      expect(c.state.inUse, isTrue);
      expect(c.state.edits, isNull, reason: 'nothing to retry');
    });
  });

  group('HubEmailCubit', () {
    test('loads the hub mail and its cameras', () async {
      final c = HubEmailCubit(fakeHub());
      addTearDown(c.close);
      await c.load();
      final s = c.state;
      expect(s.settings!.available, isTrue);
      expect(s.draft, s.settings!.request);
      expect(s.cameras, isNotEmpty);
      expect(s.dirty, isFalse);
      expect(s.hasPassword, isTrue);
    });

    test(
      'a camera picks its kinds; the password goes only when typed',
      () async {
        final hub = fakeHub();
        final c = HubEmailCubit(hub);
        addTearDown(c.close);
        await c.load();
        c.setKinds(DemoHub.garageId, [Detection.motion]);
        await c.save();
        final first = hub.hubEmailWrites.single;
        expect(first.password, isNull, reason: 'kept');
        expect(
          first.cameras.firstWhere((x) => x.cameraId == DemoHub.garageId).kinds,
          [Detection.motion],
        );
        c
          ..setPassword('smtp-secret')
          ..setRecipient(1, 'you@example.com')
          ..setRecipient(0, '');
        expect(c.state.draft!.recipients, ['you@example.com']);
        await c.save();
        expect(hub.hubEmailWrites.last.password, 'smtp-secret');
        expect(c.state.draft!.password, isNull, reason: 'gone once saved');
        expect(c.state.hasPassword, isTrue);
        // No more than the hub mails.
        for (var i = 0; i < 9; i++) {
          c.setRecipient(99, 'r$i@example.com');
        }
        expect(c.state.draft!.recipients, hasLength(hubEmailMaxRecipients));
      },
    );

    test('security moves the port when it was the usual one', () async {
      final c = HubEmailCubit(fakeHub());
      addTearDown(c.close);
      await c.load();
      expect(c.state.draft!.port, 465);
      c.setSecurity(SmtpSecurity.starttls);
      expect(c.state.draft!.port, 587);
      c
        ..setPort(2525)
        ..setSecurity(SmtpSecurity.tls);
      expect(c.state.draft!.port, 2525, reason: 'set by hand');
    });

    test('quiet hours in the phone zone; a day stays', () async {
      final c = HubEmailCubit(
        fakeHub(),
        timeZone: const LocalTimeZone('Europe/Lisbon'),
      );
      addTearDown(c.close);
      await c.load();
      await c.setQuietHours(on: true);
      final q = c.state.draft!.quietHours!;
      expect(q.timeZone, 'Europe/Lisbon');
      Weekday.values.forEach(c.toggleDay);
      expect(c.state.draft!.quietHours!.days, hasLength(1));
      c.setTimes(start: q.end, end: q.end);
      expect(c.state.draft!.quietHours, isNotNull, reason: 'start != end');
    });

    test('the test mails what is saved', () async {
      final hub = fakeHub();
      final c = HubEmailCubit(hub);
      addTearDown(c.close);
      await c.load();
      await c.test();
      expect(hub.deliveryTests, ['hub']);
      expect(c.state.effect, DeliveryEffect.testSent);
    });

    blocTest<HubEmailCubit, HubEmailState>(
      'only the owner reads it',
      build: () => HubEmailCubit(fakeHub(role: HubRole.admin)),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.settings, isNull);
        expect(c.state.failure?.kind, FailureKind.forbidden);
      },
    );
  });

  group('WeekEditorCubit', () {
    test('a tap switches an hour, a drag paints the same', () {
      final c = WeekEditorCubit(AlarmWeek.never(Trigger.motion).hours);
      addTearDown(c.close);
      c.start(1, 22); // Monday 22:00
      expect(c.state.on(1, 22), isTrue);
      c
        ..paint(1, 23)
        ..paint(2, 0)
        ..paint(1, 23) // already on: no change
        ..end()
        ..paint(3, 3); // after the drag: nothing
      expect('1'.allMatches(c.state.hours).length, 3);
      expect(c.state.dirty, isTrue);
      // Starting on an on hour erases.
      c
        ..start(1, 22)
        ..paint(1, 23);
      expect('1'.allMatches(c.state.hours).length, 1);
      c.fill(on: true);
      expect(c.state.all, isTrue);
      c.fill(on: false);
      expect(c.state.none && !c.state.dirty, isTrue);
    });
  });

  group('the camera has one FTP destination (Phone only)', () {
    PlanBuilderCubit plan(FakeHubRepository hub) {
      final cloud = FakeRecordingCloud(clock: testClock);
      return PlanBuilderCubit(
        hub: hub,
        cloud: cloud,
        purchases: FakeRecordingPurchases(onSwitched: cloud.subscribe),
        cameraId: DemoHub.livingId,
        selfUpload: true,
      );
    }

    Future<FakeHubRepository> ownersFtpOn() async {
      final hub = fakeHub();
      final f = (await hub.cameraFtp(DemoHub.livingId)).valueOrNull!;
      await hub.setCameraFtp(
        DemoHub.livingId,
        CameraFtpPatch(
          revision: f.revision,
          enabled: true,
          server: 'nas.local',
        ),
      );
      hub.ftpWrites.clear();
      return hub;
    }

    test(
      'a plan says it replaces the owner FTP, and waits to be told',
      () async {
        final hub = await ownersFtpOn();
        final c = plan(hub);
        addTearDown(c.close);
        await c.load();
        expect(c.state.ownFtp?.server, 'nas.local');
        await c.save();
        expect(hub.ftpWrites, isEmpty, reason: 'not without the owner');
        expect(c.state.busy, isFalse);
        await c.save(replaceFtp: true);
        final off = hub.ftpWrites.single.$2;
        expect((off.enabled, off.server), (false, null), reason: 'only off');
        expect(c.state.ownFtp, isNull);
        expect(c.state.effect, isNot(PlanBuilderEffect.failed));
      },
    );

    test("an FTP that is off or cloud recording's asks nothing", () async {
      final hub = fakeHub();
      final c = plan(hub);
      addTearDown(c.close);
      await c.load();
      expect(c.state.ownFtp, isNull);
      hub.useFtpForCloudRecording(DemoHub.livingId, on: true);
      await c.load();
      expect(c.state.ownFtp, isNull);
    });
  });
}
