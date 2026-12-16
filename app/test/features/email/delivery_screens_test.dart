import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_delivery.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/email/presentation/cubit/camera_email_cubit.dart';
import 'package:camstead/features/email/presentation/cubit/hub_email_cubit.dart';
import 'package:camstead/features/email/presentation/screens/camera_email_screen.dart';
import 'package:camstead/features/email/presentation/screens/hub_email_screen.dart';
import 'package:camstead/features/email/presentation/screens/week_editor_screen.dart';
import 'package:camstead/features/ftp/presentation/cubit/camera_ftp_cubit.dart';
import 'package:camstead/features/ftp/presentation/screens/camera_ftp_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A phone's width, and tall enough that the whole form is built (lists
/// build lazily).
void phoneSized(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 7500)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

/// The hub inside the app in Phone only: it mails nothing.
class PhoneOnlyHub extends FakeHubRepository {
  PhoneOnlyHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<HubEmail>> hubEmail() async => const Ok(
    HubEmail(
      available: false,
      enabled: false,
      server: '',
      port: 587,
      security: SmtpSecurity.starttls,
      username: '',
      hasPassword: false,
      from: '',
      recipients: [],
      intervalSeconds: 300,
      picture: true,
      cameras: [],
    ),
  );
}

final Camera _living = DemoHub.cameras(testNow)
    .firstWhere((c) => c.id == DemoHub.livingId);
final Camera _door = DemoHub.cameras(testNow)
    .firstWhere((c) => c.id == DemoHub.doorId);

Future<void> _type(WidgetTester tester, String row, String text) async {
  await tester.ensureVisible(find.byKey(Key(row)));
  await tester.tap(find.byKey(Key(row)));
  await tester.pumpAndSettle();
  await tester.enterText(find.byKey(Key('$row.field')), text);
  await tester.tap(find.byKey(const Key('delivery.fieldDone')));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets("the owner edits the camera's email, saves, then tests it", (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = CameraEmailCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: cubit,
          child: CameraEmailView(camera: _living),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Set'), findsOneWidget, reason: 'the password row');
    expect(find.text('m***e@example.com'), findsOneWidget);
    await _type(tester, 'email.server', 'smtp.example.org');
    expect(find.text('smtp.example.org'), findsOneWidget);
    await _type(tester, 'email.recipient.1', 'family@example.com');
    // Unsaved: the test checks what's saved, so it waits.
    await tester.ensureVisible(find.byKey(const Key('email.save')));
    expect(find.byKey(const Key('email.saveToTest')), findsOneWidget);
    await tester.tap(find.byKey(const Key('email.test')));
    await tester.pumpAndSettle();
    expect(hub.deliveryTests, isEmpty);
    await tester.tap(find.byKey(const Key('email.save')));
    await tester.pumpAndSettle();
    final sent = hub.emailWrites.single.$2;
    expect(sent.server, 'smtp.example.org');
    expect(sent.recipients, [null, 'family@example.com', null]);
    expect(sent.password, isNull, reason: 'never typed');
    await tester.tap(find.byKey(const Key('email.test')));
    await tester.pumpAndSettle();
    expect(hub.deliveryTests, ['email:${DemoHub.livingId}']);
    expect(cubit.state.outcome?.ok, isTrue);
  });

  testWidgets('an admin reads it and changes nothing', (tester) async {
    phoneSized(tester);
    final hub = fakeHub(role: HubRole.admin);
    final cubit = CameraEmailCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: cubit,
          child: CameraEmailView(camera: _living),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('email.ownerOnly')), findsOneWidget);
    expect(find.byKey(const Key('email.save')), findsNothing);
    await tester.tap(find.byKey(const Key('email.server')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('email.server.field')), findsNothing);
  });

  testWidgets('a camera without email picks what the hub mails', (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = HubEmailCubit(hub);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: cubit,
          child: HubCameraEmailView(camera: _door),
        ),
      ),
    );
    await tester.pumpAndSettle();
    // The demo hub mails people and rings for the door.
    expect(
      tester
          .widget<Switch>(
            find.descendant(
              of: find.byKey(const Key('email.hub.kind.person')),
              matching: find.byType(Switch),
            ),
          )
          .value,
      isTrue,
    );
    await tester.tap(find.byKey(const Key('email.hub.kind.motion')));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('email.hub.save')));
    await tester.tap(find.byKey(const Key('email.hub.save')));
    await tester.pumpAndSettle();
    final saved = hub.hubEmailWrites.single.cameras.firstWhere(
      (c) => c.cameraId == DemoHub.doorId,
    );
    expect(saved.kinds, [
      Detection.motion,
      Detection.person,
      Detection.visitor,
    ]);
    expect(find.text('smtp.example.com'), findsOneWidget);
  });

  testWidgets("cloud recording's FTP is said, with no edit", (tester) async {
    phoneSized(tester);
    final hub = fakeHub()..useFtpForCloudRecording(DemoHub.livingId, on: true);
    final cubit = CameraFtpCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const CameraFtpView())),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ftp.cloudRecording')), findsOneWidget);
    expect(find.byKey(const Key('ftp.openCloudRecording')), findsOneWidget);
    expect(find.byKey(const Key('ftp.save')), findsNothing);
    expect(
      find.byKey(const Key('ftp.server')),
      findsNothing,
      reason: 'no form',
    );
    expect(hub.ftpWrites, isEmpty);
  });

  testWidgets("an admin sees cloud recording's FTP, but can't open the plan", (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub(role: HubRole.admin)
      ..useFtpForCloudRecording(DemoHub.livingId, on: true);
    final cubit = CameraFtpCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const CameraFtpView())),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ftp.cloudRecording')), findsOneWidget);
    // Cloud recording is the owner's: the row says so without a way in.
    expect(
      find.descendant(
        of: find.byKey(const Key('ftp.openCloudRecording')),
        matching: find.byType(CsPressable),
      ),
      findsNothing,
    );
  });

  testWidgets('a camera with no detections: nothing for the hub to mail', (
    tester,
  ) async {
    phoneSized(tester);
    final cubit = HubEmailCubit(fakeHub());
    addTearDown(cubit.close);
    await cubit.load();
    final quiet = Camera(
      id: _door.id,
      name: _door.name,
      brand: 'rtsp',
      host: _door.host,
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(),
    );
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: cubit,
          child: HubCameraEmailView(camera: quiet),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('email.hub.noDetections')), findsOneWidget);
  });

  testWidgets('FTP: pictures alone have no quality; plain FTP warns', (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = CameraFtpCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const CameraFtpView())),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ftp.stream')), findsOneWidget);
    await tester.ensureVisible(find.byKey(const Key('ftp.content.pictures')));
    await tester.tap(find.byKey(const Key('ftp.content.pictures')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ftp.stream')), findsNothing);
    expect(find.byKey(const Key('ftp.pictureInterval')), findsOneWidget);
    await tester.ensureVisible(find.byKey(const Key('ftp.security.ftp')));
    await tester.tap(find.byKey(const Key('ftp.security.ftp')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ftp.plainHelper')), findsOneWidget);
  });

  testWidgets("Phone only: the hub's email says it needs a hub", (
    tester,
  ) async {
    phoneSized(tester);
    final cubit = HubEmailCubit(PhoneOnlyHub());
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const HubEmailView())),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('hubEmail.phoneOnly')), findsOneWidget);
    expect(find.text('Needs a hub at home'), findsOneWidget);
  });

  testWidgets("the hub's email: a login without encryption warns", (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = HubEmailCubit(hub);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const HubEmailView())),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('hubEmail.noneHelper')), findsNothing);
    await tester.ensureVisible(find.byKey(const Key('hubEmail.security.none')));
    await tester.tap(find.byKey(const Key('hubEmail.security.none')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('hubEmail.noneHelper')), findsOneWidget);
    await _type(tester, 'hubEmail.password', 'smtp-secret');
    expect(find.text('smtp-secret'), findsNothing, reason: 'never shown');
    await tester.ensureVisible(find.byKey(const Key('hubEmail.save')));
    await tester.tap(find.byKey(const Key('hubEmail.save')));
    await tester.pumpAndSettle();
    expect(hub.hubEmailWrites.single.password, 'smtp-secret');
    expect(hub.hubEmailWrites.single.security, SmtpSecurity.none);
  });

  testWidgets('the week editor paints hours and hands them back', (
    tester,
  ) async {
    phoneSized(tester);
    String? result;
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (context, _) => Scaffold(
            body: TextButton(
              key: const Key('open'),
              onPressed: () async => result = await context.push<String>(
                '/week',
                extra: WeekEditorArgs(
                  title: 'Motion',
                  week: AlarmWeek.never(Trigger.motion),
                  editable: true,
                ),
              ),
              child: const Text('open'),
            ),
          ),
        ),
        GoRoute(
          path: '/week',
          builder: (context, state) =>
              WeekEditorScreen(args: state.extra! as WeekEditorArgs),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await tester.tap(find.byKey(const Key('open')));
    await tester.pumpAndSettle();
    expect(find.text('Motion hours'), findsOneWidget);
    // A drag across the first row: Monday from 00:00.
    final grid = find.byKey(const Key('week.grid'));
    final box = tester.getRect(grid);
    final start = Offset(box.left + 48 + 4, box.top + 30);
    await tester.dragFrom(start, const Offset(80, 0));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('week.save')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    // Monday is the camera's day 1 (its week starts on Sunday).
    expect(result!.substring(0, 24), '0' * 24, reason: 'Sunday untouched');
    expect(result!.substring(24, 26), '11');
    expect('1'.allMatches(result!).length, greaterThan(2));
  });

  test('the demo cameras: the E1 Pro mails and uploads, the door not', () {
    expect(_living.capabilities.cameraEmail, isTrue);
    expect(_living.capabilities.cameraFtp, isTrue);
    expect(_door.capabilities.cameraEmail, isFalse);
    expect(
      demoCameraFtp(DemoHub.livingId, cloudRecording: true).active,
      isTrue,
    );
  });
}
