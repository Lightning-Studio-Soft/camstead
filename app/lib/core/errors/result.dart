import 'package:equatable/equatable.dart';

/// A value or a typed failure. Repositories return this instead of throwing.
sealed class Result<T> {
  const Result();

  bool get isOk => this is Ok<T>;

  T? get valueOrNull => switch (this) {
    Ok<T>(:final value) => value,
    Err<T>() => null,
  };

  AppFailure? get failureOrNull => switch (this) {
    Ok<T>() => null,
    Err<T>(:final failure) => failure,
  };

  R when<R>({
    required R Function(T value) ok,
    required R Function(AppFailure failure) err,
  }) => switch (this) {
    Ok<T>(:final value) => ok(value),
    Err<T>(:final failure) => err(failure),
  };

  Result<R> map<R>(R Function(T value) f) => switch (this) {
    Ok<T>(:final value) => Ok(f(value)),
    Err<T>(:final failure) => Err(failure),
  };
}

final class Ok<T> extends Result<T> {
  const Ok(this.value);
  final T value;

  @override
  String toString() => 'Ok($value)';
}

final class Err<T> extends Result<T> {
  const Err(this.failure);
  final AppFailure failure;

  @override
  String toString() => 'Err($failure)';
}

/// Failure kinds the UI knows how to word (contracts/hub-api.md → Errors).
enum FailureKind {
  /// Nothing answered: the phone is away from home or the hub is down.
  offline,

  /// The hub doesn't know this device any more (401): unpair.
  unauthorized,

  /// The role can't do this (403).
  forbidden,

  /// The free relay allowance is used up (409 `relay_limit`, ADR 0015):
  /// video over the relay waits until the 1st.
  relayLimit,

  /// A guest outside their set hours (403 `outside_hours`).
  outsideHours,
  notFound,
  invalidRequest,
  pairingCodeInvalid,
  cameraOffline,
  cameraAuthFailed,
  unsupported,
  rateLimited,

  /// The clip is still recording (409): edits wait until it finishes.
  clipRecording,

  /// The hub presented a certificate other than the pinned one.
  pinMismatch,

  /// The QR code or pasted link isn't a Camstead pairing link.
  invalidLink,

  /// The address answered as a different hub than the link names.
  hubMismatch,
  server,
  unknown,
}

class AppFailure extends Equatable implements Exception {
  const AppFailure(
    this.kind, {
    this.code,
    this.message,
    this.status,
    this.detail,
  });

  final FailureKind kind;

  /// Hub `error.code`, e.g. `camera_auth_failed`.
  final String? code;

  /// Hub `error.message` (English, for logs) or a debug description.
  final String? message;
  final int? status;

  /// What the error carries besides its words: for `choose_channel`, the
  /// NVR's or Home Hub's cameras (`DeviceChannels`).
  final Object? detail;

  @override
  List<Object?> get props => [kind, code, message, status, detail];

  @override
  String toString() => 'AppFailure($kind, $code, $status, $message)';
}
