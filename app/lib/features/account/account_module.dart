import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/data/browser_sign_in.dart';
import 'package:camstead/features/account/data/cloud_account_repository.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/data/social_sign_in.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/account/presentation/widgets/terms_line.dart';
import 'package:get_it/get_it.dart';

/// The optional Camstead account (ADR 0014). Hidden when the build has no
/// `CLOUD_URL`. Camstead cloud's client ([CloudApi]: the phone's headers,
/// the bearer token refreshed when it expires) is shared by the account,
/// plans and homes. Tests may register their own [AccountRepository] (and
/// [CloudApi]) first.
void registerAccount(GetIt getIt) {
  if (!getIt.isRegistered<CloudApi>()) {
    getIt.registerLazySingleton<CloudApi>(
      () => CloudApi.create(
        cloudUrl: getIt<Env>().cloudUrl,
        identity: getIt(),
        secrets: getIt(),
        clock: getIt<AppClock>().clock,
      ),
    );
  }
  if (!getIt.isRegistered<AccountRepository>()) {
    getIt.registerLazySingleton<AccountRepository>(() {
      final env = getIt<Env>();
      final api = getIt<CloudApi>();
      return CloudAccountRepository(
        dio: api.dio,
        tokens: api.tokens,
        apple: const PlatformAppleSignIn(),
        google: PlatformGoogleSignIn(
          serverClientId: env.googleServerClientId,
          iosClientId: env.googleIosClientId,
        ),
        // A computer signs in to Apple and Google on the cloud's page in
        // the browser (ADR 0111): no OAuth secret in the app.
        browser: PlatformCaps.current.browserSignIn
            ? BrowserSignIn(cloudUrl: env.cloudUrl)
            : null,
      );
    });
  }
  // Who agreed to which terms (contracts/accounts.md "Accepting the
  // terms"): asked on the root navigator, and with no account too.
  getIt.registerLazySingleton<TermsCubit>(
    () => TermsCubit(
      prefs: getIt<LocalPrefs>(),
      clock: getIt<AppClock>(),
      repository: getIt<Env>().accountsEnabled
          ? getIt<AccountRepository>()
          : null,
      presenter: presentTermsOverRoot,
    )..start().ignore(),
    dispose: (c) => unawaited(c.close()),
  );
  getIt.registerLazySingleton<AccountCubit>(
    () =>
        AccountCubit(repository: getIt(), terms: getIt<TermsCubit>())
          ..load().ignore(),
    dispose: (c) => unawaited(c.close()),
  );
}
