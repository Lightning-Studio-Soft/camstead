import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/email_sign_in_cubit.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/account/presentation/screens/email_sign_in_screen.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../features/account/account_fakes.dart';
import '../features/plans/plans_fakes.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

BlocProvider<AccountCubit> _account(AccountState s) =>
    BlocProvider<AccountCubit>(create: (_) => SeededAccount(s));

BlocProvider<EmailSignInCubit> _email(EmailSignInState s) =>
    BlocProvider<EmailSignInCubit>(create: (_) => SeededEmail(s));

void main() {
  setUpAll(() {
    GetIt.I
      ..registerSingleton<AppClock>(AppClock(testClock))
      ..registerSingleton<PlansCubit>(
        SeededPlans(plansState(entitlements: plusActive)),
      );
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'account signed out',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        _account(
          const AccountState(
            loaded: true,
            appleAvailable: true,
            googleAvailable: true,
          ),
        ),
      ],
      const AccountView(),
    ),
  );

  // ADR 0111: Google waits on Camstead cloud's page in the browser.
  const waiting = AccountState(
    loaded: true,
    appleAvailable: true,
    googleAvailable: true,
    browser: true,
    busy: SignInProvider.google,
  );

  screenGolden(
    'account browser waiting',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [_account(waiting)],
      const AccountView(),
    ),
  );

  desktopGolden(
    'account browser waiting',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      providers: [_account(waiting)],
      const AccountView(),
    ),
  );

  screenGolden(
    'account signed in',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        _account(AccountState(loaded: true, account: sam, devices: samDevices)),
      ],
      const AccountView(),
    ),
  );

  screenGolden(
    'account email',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        _account(const AccountState(loaded: true)),
        _email(const EmailSignInState()),
      ],
      const EmailSignInView(),
    ),
  );

  screenGolden(
    'account email code',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        _account(const AccountState(loaded: true)),
        _email(
          const EmailSignInState(
            step: EmailStep.code,
            email: 'sam@example.com',
            failure: AppFailure(
              FailureKind.invalidRequest,
              code: 'invalid_code',
            ),
          ),
        ),
      ],
      const EmailSignInView(),
    ),
  );
}
