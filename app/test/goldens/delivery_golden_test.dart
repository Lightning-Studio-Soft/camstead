import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/demo_delivery.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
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
import 'package:get_it/get_it.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

final List<Camera> _cameras = DemoHub.cameras(testNow);
final Camera _living = _cameras.firstWhere((c) => c.id == DemoHub.livingId);
final Camera _door = _cameras.firstWhere((c) => c.id == DemoHub.doorId);

class _SeededEmail extends CameraEmailCubit {
  _SeededEmail(HubRepository hub, CameraEmailState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededFtp extends CameraFtpCubit {
  _SeededFtp(HubRepository hub, CameraFtpState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededHubEmail extends HubEmailCubit {
  _SeededHubEmail(super.hub, HubEmailState s) {
    emit(s);
  }
}

Widget _email(HubRepository hub) => BlocProvider<CameraEmailCubit>(
  create: (_) => _SeededEmail(
    hub,
    CameraEmailState(loading: false, email: demoCameraEmail(DemoHub.livingId)),
  ),
  child: CameraEmailView(camera: _living),
);

/// The owner's own server, set up: FTPS, passive, a folder, the sub
/// stream's video on motion and people.
CameraFtp _ownersFtp() {
  final base = demoCameraFtp(DemoHub.livingId);
  return base.applied(
    CameraFtpPatch(
      revision: base.revision,
      enabled: true,
      server: 'nas.local',
      transfer: FtpTransfer.passive,
      username: 'ca**ra',
      password: 'x',
      folder: 'cameras/living-room',
    ),
    'demo-ftp-1',
  );
}

Widget _ftp(CameraFtp ftp) => BlocProvider<CameraFtpCubit>(
  create: (_) =>
      _SeededFtp(fakeHub(), CameraFtpState(loading: false, ftp: ftp)),
  child: const CameraFtpView(),
);

HubEmailState _hubState(HubEmail settings) => HubEmailState(
  loading: false,
  settings: settings,
  draft: settings.request,
  cameras: _cameras,
);

/// Email alerts and FTP uploads (contracts/hub-api.md): the camera's own
/// email as the owner and an admin see it, the hub's mail for a camera
/// that can't mail and in Phone only, the camera's FTP (the owner's and
/// cloud recording's), Settings → Email, and the week editor.
void main() {
  // The last mail's time.
  setUpAll(() => GetIt.I.registerSingleton<AppClock>(AppClock(testClock)));
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'email',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1900),
      _email(fakeHub()),
    ),
  );

  screenGolden(
    'email read only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _email(fakeHub(role: HubRole.admin)),
    ),
  );

  screenGolden(
    'email hub camera',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<HubEmailCubit>(
        create: (_) => _SeededHubEmail(fakeHub(), _hubState(demoHubEmail())),
        child: HubCameraEmailView(camera: _door),
      ),
    ),
  );

  screenGolden(
    'email phone only',
    (spec, scale) =>
        phone(spec: spec, scale: scale, const PhoneOnlyEmailView()),
  );

  screenGolden(
    'ftp',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1900),
      _ftp(_ownersFtp()),
    ),
  );

  screenGolden(
    'ftp cloud recording',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _ftp(demoCameraFtp(DemoHub.livingId, cloudRecording: true)),
    ),
  );

  screenGolden(
    'hub email',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2000),
      BlocProvider<HubEmailCubit>(
        create: (_) => _SeededHubEmail(
          fakeHub(),
          _hubState(
            HubEmail(
              available: true,
              enabled: true,
              server: 'smtp.example.com',
              port: 465,
              security: SmtpSecurity.tls,
              username: 'hub@example.com',
              hasPassword: true,
              from: 'hub@example.com',
              recipients: const ['me@example.com', 'family@example.com'],
              intervalSeconds: 300,
              picture: true,
              quietHours: const GuestHours(
                days: [
                  Weekday.mon,
                  Weekday.tue,
                  Weekday.wed,
                  Weekday.thu,
                  Weekday.fri,
                ],
                start: '23:00',
                end: '07:00',
                timeZone: 'America/New_York',
              ),
              cameras: demoHubEmail().cameras,
              lastSentAt: testNow.subtract(const Duration(minutes: 12)),
            ),
          ),
        ),
        child: const HubEmailView(),
      ),
    ),
  );

  screenGolden(
    'hub email phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      BlocProvider<HubEmailCubit>(
        create: (_) => _SeededHubEmail(
          fakeHub(),
          _hubState(
            const HubEmail(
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
          ),
        ),
        child: const HubEmailView(),
      ),
    ),
  );

  screenGolden(
    'email week',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      WeekEditorScreen(
        args: WeekEditorArgs(
          title: 'Motion',
          week: AlarmWeek(trigger: Trigger.motion, hours: demoNights),
          editable: true,
        ),
      ),
    ),
  );
}
