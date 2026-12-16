import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum CloudSignInStep {
  /// The account's password (its email is the camera's user name).
  password,

  /// The one-time code the account sent.
  code,

  /// The maker's consent page, then the address it ended on (Google Nest,
  /// ADR 0064).
  consent,

  /// Signed in: every camera of the account takes the new sign-in.
  done,
}

class CloudSignInState extends Equatable {
  const CloudSignInState({
    this.step = CloudSignInStep.password,
    this.sentTo,
    this.busy = false,
    this.failure,
    this.camera,
    this.consentUrl,
  });

  final CloudSignInStep step;

  /// The consent page to open (`maker_consent_needed`'s `url`).
  final String? consentUrl;

  /// Where the code went (`maker_code_needed`'s `sentTo`), once asked for.
  final String? sentTo;
  final bool busy;

  /// Why the last try failed (shown under its field).
  final AppFailure? failure;

  /// The camera once signed in again.
  final Camera? camera;

  CloudSignInState copyWith({
    CloudSignInStep? step,
    String? sentTo,
    bool? busy,
    AppFailure? failure,
    bool clearFailure = false,
    Camera? camera,
    String? consentUrl,
  }) => CloudSignInState(
    step: step ?? this.step,
    sentTo: sentTo ?? this.sentTo,
    busy: busy ?? this.busy,
    failure: clearFailure ? null : (failure ?? this.failure),
    camera: camera ?? this.camera,
    consentUrl: consentUrl ?? this.consentUrl,
  );

  @override
  List<Object?> get props => [step, sentTo, busy, failure, camera, consentUrl];
}

/// A Ring camera whose sign-in Ring revoked (ADR 0061): the account's
/// password (`PUT …/password`), then the code Ring sends (`maker_code_needed`),
/// sent again with it. The password stays in this cubit, never in its
/// state, and goes with the cubit.
class CloudSignInCubit extends Cubit<CloudSignInState> {
  CloudSignInCubit({required HubRepository hub, required this.cameraId})
    : _hub = hub,
      super(const CloudSignInState());

  final HubRepository _hub;
  final String cameraId;
  String? _password;
  MakerApiKey? _key;

  static const noPassword = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_password',
  );
  static const noCode = AppFailure(FailureKind.invalidRequest, code: 'no_code');
  static const noKey = AppFailure(FailureKind.invalidRequest, code: 'no_key');

  /// The account's password; a Wyze camera's developer [key] too (ADR
  /// 0070), when [needsKey]. Both stay here, never in the state.
  Future<void> submitPassword(
    String password, {
    MakerApiKey? key,
    bool needsKey = false,
    bool optional = false,
  }) async {
    if (state.busy) return;
    // Roborock's sign-in is its code; the camera's pattern may be none.
    if (password.isEmpty && !optional) {
      emit(state.copyWith(failure: noPassword));
      return;
    }
    final k = key == null
        ? null
        : MakerApiKey(keyId: key.keyId.trim(), apiKey: key.apiKey.trim());
    if (needsKey && (k == null || k.keyId.isEmpty || k.apiKey.isEmpty)) {
      emit(state.copyWith(failure: noKey));
      return;
    }
    _password = password;
    _key = k;
    emit(state.copyWith(busy: true, clearFailure: true));
    _settle(await _hub.setCameraPassword(cameraId, password, makerKey: k));
  }

  Future<void> submitCode(String code) async {
    final password = _password;
    if (state.busy || password == null) return;
    final c = code.trim();
    if (c.isEmpty) {
      emit(state.copyWith(failure: noCode));
      return;
    }
    emit(state.copyWith(busy: true, clearFailure: true));
    _settle(
      await _hub.setCameraPassword(
        cameraId,
        password,
        makerCode: c,
        makerKey: _key,
      ),
    );
  }

  /// A Google Nest camera (ADR 0064): no password, the hub keeps the
  /// camera's client; it names Google's consent page (the `consent` step).
  Future<void> startConsent() async {
    if (state.busy) return;
    emit(
      state.copyWith(
        step: CloudSignInStep.consent,
        busy: true,
        clearFailure: true,
      ),
    );
    _settle(
      await _hub.setCameraPassword(cameraId, '', oauth: const OAuthSignIn()),
    );
  }

  /// What the browser ended on after Google's consent page.
  Future<void> submitConsent(String pasted) async {
    if (state.busy) return;
    final p = pasted.trim();
    if (p.isEmpty) return;
    emit(state.copyWith(busy: true, clearFailure: true));
    _settle(
      await _hub.setCameraPassword(cameraId, '', oauth: OAuthSignIn(code: p)),
    );
  }

  /// Back to the password from the code.
  void back() =>
      emit(state.copyWith(step: CloudSignInStep.password, clearFailure: true));

  void _settle(Result<Camera> r) {
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        _password = null;
        _key = null;
        emit(
          state.copyWith(
            step: CloudSignInStep.done,
            busy: false,
            camera: value,
            clearFailure: true,
          ),
        );
      case Err(:final failure) when failure.code == MakerCodeNeeded.code:
        final sentTo = switch (failure.detail) {
          MakerCodeNeeded(:final sentTo) => sentTo,
          _ => null,
        };
        emit(
          state.copyWith(
            step: CloudSignInStep.code,
            sentTo: sentTo,
            busy: false,
            clearFailure: true,
          ),
        );
      case Err(:final failure) when failure.code == MakerConsentNeeded.code:
        emit(
          state.copyWith(
            step: CloudSignInStep.consent,
            consentUrl: switch (failure.detail) {
              MakerConsentNeeded(:final url) => url,
              _ => null,
            },
            busy: false,
            clearFailure: true,
          ),
        );
      case Err(:final failure)
          when failure.code == 'camera_auth_failed' &&
              state.step != CloudSignInStep.consent:
        emit(
          state.copyWith(
            step: CloudSignInStep.password,
            busy: false,
            failure: failure,
          ),
        );
      case Err(:final failure):
        emit(state.copyWith(busy: false, failure: failure));
    }
  }
}
