import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/hub_setup/data/hub_setup_mail.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_setup_cubit.dart';
import 'package:flutter/services.dart';
import 'package:get_it/get_it.dart';

/// Set up a hub (ADR 0103). Email me goes through Camstead cloud only in a
/// build with `CLOUD_URL` and a signed-in account; tests and journeys may
/// register their own [HubSetupMail] and [HubSetupAccount] first.
void registerHubSetup(GetIt getIt) {
  if (!getIt.isRegistered<HubSetupMail>()) {
    getIt.registerLazySingleton<HubSetupMail>(
      () => getIt<Env>().accountsEnabled
          ? CloudHubSetupMail(getIt<CloudApi>().dio)
          : const NoHubSetupMail(),
    );
  }
  if (!getIt.isRegistered<HubSetupAccount>()) {
    getIt.registerSingleton<HubSetupAccount>(
      HubSetupAccount(() => _signedInEmail(getIt)),
    );
  }
  getIt.registerFactoryParam<HubSetupCubit, HubSetupMessage, void>(
    (message, _) => HubSetupCubit(
      mail: getIt(),
      sharer: getIt<Sharer>(),
      message: message,
      accountEmail: getIt<HubSetupAccount>().email,
      openMail: Links.openExternal,
      copy: (text) => Clipboard.setData(ClipboardData(text: text)),
    ),
  );
}

/// The signed-in account's address, when this build has the account.
String? _signedInEmail(GetIt getIt) {
  if (!getIt.isRegistered<Env>() ||
      !getIt<Env>().accountsEnabled ||
      !getIt.isRegistered<AccountCubit>()) {
    return null;
  }
  final email = getIt<AccountCubit>().state.account?.email;
  return email == null || email.isEmpty ? null : email;
}
