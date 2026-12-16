import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';

/// Failure codes the cloud recording screens word (contracts/recording.md).
abstract final class RecordingErrors {
  /// The account doesn't own this hub (403).
  static const notHubOwner = 'not_hub_owner';

  /// The account's total would pass the top tier (409).
  static const tooLarge = 'plan_too_large';

  /// No cloud recording on this cloud (503).
  static const unavailable = 'recording_unavailable';

  /// No account on this phone.
  static const signedOut = 'signed_out';

  /// The hub has no read credentials for the bucket (409).
  static const cloudUnavailable = 'cloud_unavailable';

  /// A cloud clip sealed with a key the hub wasn't given (409, ADR 0035).
  static const needsKey = 'needs_key';
}

/// The account's cloud recording plans (contracts/recording.md → Account).
/// Every call needs the account; signed out answers [RecordingErrors.signedOut].
abstract interface class RecordingCloud {
  /// `GET /v1/recording`.
  Future<Result<RecordingEntitlement>> plans();

  /// `PUT /v1/recording/cameras/{hubId}/{cameraId}`: asks for this plan
  /// (applied at once when it costs the same or less, else `pending` until
  /// the tier covers it).
  Future<Result<RecordingEntitlement>> put(
    String hubId,
    String cameraId,
    RecordingCameraRequest request,
  );

  /// `DELETE …`: the camera's plan ends (clips stay 30 days).
  Future<Result<RecordingEntitlement>> remove(String hubId, String cameraId);

  /// `PUT /v1/recording/covered/{hubId}/{cameraId}`: leaves a camera out of
  /// the paid cloud bundle ([off]) or puts it back (ADR 0118). `404` for a
  /// camera its hub never reported.
  Future<Result<RecordingEntitlement>> setCovered(
    String hubId,
    String cameraId, {
    required bool off,
  });

  /// `GET /v1/recording/clip-key` (ADR 0035): the public key camera
  /// uploads are sealed with; null while "Encrypt with your key" is off.
  Future<Result<ClipKey?>> clipKey();

  /// `PUT /v1/recording/clip-key`: from now on the ingest seals with it.
  Future<Result<ClipKey>> setClipKey(ClipKeyRequest request);

  /// `DELETE /v1/recording/clip-key`: new clips are stored plain again.
  Future<Result<void>> deleteClipKey();

  /// `GET /v1/recording/clip-keys`: the keyring sealed with the recovery
  /// code's key, for a new phone; null without one.
  Future<Result<ClipKeys?>> clipKeys();

  /// `PUT /v1/recording/clip-keys`.
  Future<Result<void>> putClipKeys(ClipKeysRequest request);
}
