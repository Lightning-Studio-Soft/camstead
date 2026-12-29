import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/local_hub_probe.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

enum PhoneSetupStatus {
  idle,
  working,

  /// A computer: another hub already runs here ([PhoneSetupState.found]),
  /// so this app pairs with it instead of starting its own.
  found,
  done,
  failed,
}

class PhoneSetupState extends Equatable {
  const PhoneSetupState({
    this.status = PhoneSetupStatus.idle,
    this.failure,
    this.found,
  });

  final PhoneSetupStatus status;
  final AppFailure? failure;

  /// The hub that answers on this computer.
  final LocalHub? found;

  @override
  List<Object?> get props => [status, failure, found];
}

/// "Phone only" on Welcome (ADR 0012, 0018): starts the hub built into the
/// app and pairs with it as its owner, like pairing any hub.
///
/// On a computer ("This computer", ADR 0109) the same, then [home]: the
/// hub becomes the home's (the tray, opening at login), and Windows lets
/// phones in through its firewall (`allowIncoming`). First `findLocal`
/// looks for a hub already running on this computer: one computer runs
/// one hub.
class PhoneSetupCubit extends Cubit<PhoneSetupState> {
  PhoneSetupCubit({
    required PhoneHub phoneHub,
    required HubSessions sessions,
    required Future<Result<PairedHub>> Function(PairLink link) pair,
    this.home = false,
    Future<void> Function(String name)? rename,
    Future<LocalHub?> Function()? findLocal,
    Future<bool> Function()? allowIncoming,
  }) : _phone = phoneHub,
       _sessions = sessions,
       _pair = pair,
       _rename = rename,
       _findLocal = findLocal,
       _allowIncoming = allowIncoming,
       super(const PhoneSetupState());

  final PhoneHub _phone;
  final HubSessions _sessions;
  final Future<Result<PairedHub>> Function(PairLink) _pair;

  /// It becomes the hub of the home once paired (a computer).
  final bool home;

  /// Names the hub that was just set up.
  final Future<void> Function(String name)? _rename;
  final Future<LocalHub?> Function()? _findLocal;
  final Future<bool> Function()? _allowIncoming;

  /// [name]: what the new home is called; a hub starts as "Home".
  Future<void> setUp({String? name}) async {
    if (state.status == PhoneSetupStatus.working) return;
    emit(const PhoneSetupState(status: PhoneSetupStatus.working));
    try {
      // Not when this app's own hub is the one set up already.
      final own = _phone.hubId;
      if (_findLocal case final find?
          when own == null || !_sessions.hubs.any((h) => h.id == own)) {
        if (await find() case final other?) {
          if (isClosed) return;
          Log.i('phone-hub', 'a hub runs on this computer already');
          emit(PhoneSetupState(status: PhoneSetupStatus.found, found: other));
          return;
        }
      }
      final info = await _phone.start();
      if (_sessions.hubs.any((h) => h.id == info.hubId)) {
        // Set up before: show it again.
        await _sessions.switchTo(info.hubId);
        await _becomeHome();
        return _finish(const Ok(null));
      }
      // The hub kept its cameras but this phone lost its pairing: pair as
      // its owner again.
      if (info.devices > 0) await _phone.unpairAll();
      final r = await _pair(PairLink.parse(await _phone.pairLink()));
      if (r is Ok) {
        await _becomeHome();
        if (name != null) await _rename?.call(name);
      }
      _finish(r.map((_) {}));
    } on Object catch (e) {
      Log.w('phone-hub', 'setup failed', e);
      _finish(Err(AppFailure(FailureKind.unknown, message: '$e')));
    }
  }

  /// A computer: paired over loopback, it now opens to the home network.
  Future<void> _becomeHome() async {
    if (!home || _phone.home) return;
    await _phone.setHome(home: true);
    // A refusal isn't a failure: Settings → Hub offers it again.
    if (_allowIncoming case final allow?) await allow();
  }

  void _finish(Result<void> r) {
    if (isClosed) return;
    emit(switch (r) {
      Ok() => const PhoneSetupState(status: PhoneSetupStatus.done),
      Err(:final failure) => PhoneSetupState(
        status: PhoneSetupStatus.failed,
        failure: failure,
      ),
    });
  }
}

/// The setup for the device the app runs on: Phone only on a phone; on a
/// computer that can be the hub, the home's hub, after looking for one
/// already running here (ADR 0109).
PhoneSetupCubit thisDeviceSetup({
  PlatformCaps? caps,
  Future<Result<PairedHub>> Function(PairLink link)? pair,
}) {
  final getIt = GetIt.I;
  final phone = getIt<PhoneHub>();
  final computer = (caps ?? PlatformCaps.current).desktop && phone.canBeHome;
  return PhoneSetupCubit(
    phoneHub: phone,
    sessions: getIt<HubSessions>(),
    pair: pair ?? getIt<PairingRepository>().pair,
    home: computer,
    rename: nameActiveHub,
    findLocal: computer && getIt.isRegistered<LocalHubProbe>()
        ? () => getIt<LocalHubProbe>().find(except: phone.hubId)
        : null,
    allowIncoming: computer && getIt.isRegistered<HubKeepAlive>()
        ? getIt<HubKeepAlive>().allowIncoming
        : null,
  );
}

/// Names the hub that is showing, there and on this phone. A failure leaves
/// "Home": Settings renames it.
Future<void> nameActiveHub(String name) async {
  final sessions = GetIt.I<HubSessions>();
  final hub = sessions.active;
  final id = sessions.activeHub?.id;
  if (hub == null || id == null) return;
  switch (await hub.renameHub(name)) {
    case Ok(:final value):
      await sessions.renamed(id, value.name);
    case Err(:final failure):
      Log.w('phone-hub', 'the new home keeps its first name: ${failure.kind}');
  }
}
