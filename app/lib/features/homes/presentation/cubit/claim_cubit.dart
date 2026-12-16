import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum ClaimStatus { idle, asking, sent, needsSignIn, failed }

class ClaimState extends Equatable {
  const ClaimState({this.status = ClaimStatus.idle, this.failure});

  final ClaimStatus status;
  final AppFailure? failure;

  @override
  List<Object?> get props => [status, failure];
}

/// "Belongs to another home" (contracts/homes.md §3): asks the camera's
/// owner to let this person join. The owner's hub makes an invite, sealed
/// to this phone's push key; it shows up under the account's requests.
class ClaimCubit extends Cubit<ClaimState> {
  ClaimCubit({
    required HomesRepository homes,
    required Future<bool> Function() signedIn,
    required Future<String> Function() pushPublicKey,
    required Future<String> Function() deviceName,
  }) : _homes = homes,
       _signedIn = signedIn,
       _pushPublicKey = pushPublicKey,
       _deviceName = deviceName,
       super(const ClaimState());

  final HomesRepository _homes;
  final Future<bool> Function() _signedIn;
  final Future<String> Function() _pushPublicKey;
  final Future<String> Function() _deviceName;

  Future<void> askToJoin(ClaimDetail claim) async {
    if (state.status == ClaimStatus.asking) return;
    if (!await _signedIn()) {
      if (!isClosed) emit(const ClaimState(status: ClaimStatus.needsSignIn));
      return;
    }
    if (isClosed) return;
    emit(const ClaimState(status: ClaimStatus.asking));
    final r = await _homes.askToJoin(
      JoinRequestCreate(
        ask: claim.ask,
        publicKey: await _pushPublicKey(),
        deviceName: await _deviceName(),
      ),
    );
    if (isClosed) return;
    emit(
      r.when(
        ok: (_) => const ClaimState(status: ClaimStatus.sent),
        err: (f) => ClaimState(status: ClaimStatus.failed, failure: f),
      ),
    );
  }
}
