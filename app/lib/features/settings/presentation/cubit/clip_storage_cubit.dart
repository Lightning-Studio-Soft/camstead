import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/settings/domain/bucket_provider.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum TargetKind { hub, folder, bucket }

enum BucketField {
  endpoint,
  account,
  region,
  bucket,
  prefix,
  accessKey,
  secret,
}

enum ClipStorageEffect { saved, unreachable, failed }

class ClipStorageState extends Equatable {
  const ClipStorageState({
    this.loading = true,
    this.saved,
    this.draft,
    this.busy = false,
    this.problem,
    this.failure,
    this.effect,
    this.effectId = 0,
    this.provider = BucketProvider.aws,
    this.disk,
  });

  final bool loading;

  /// The bucket's service (it shapes the endpoint and the rows shown).
  final BucketProvider provider;

  /// The hub's disk and clips (`GET /v1/storage`), when it answered.
  final Storage? disk;

  /// What the hub has.
  final StorageTarget? saved;

  /// What's on screen.
  final StorageTarget? draft;

  /// Saving (the hub tests the target first).
  final bool busy;

  /// Why the hub couldn't use the target, in its words.
  final String? problem;
  final AppFailure? failure;
  final ClipStorageEffect? effect;
  final int effectId;

  TargetKind get kind => switch (draft?.target) {
    FolderTarget() => TargetKind.folder,
    BucketTarget() => TargetKind.bucket,
    _ => TargetKind.hub,
  };

  /// Every value a bucket needs (a folder or the hub are always ready).
  bool get ready => switch (draft?.target) {
    BucketTarget(:final endpoint, :final region, :final bucket) =>
      bucket.isNotEmpty && provider.ready(endpoint: endpoint, region: region),
    FolderTarget(:final path) => path.isNotEmpty,
    _ => true,
  };

  /// Something to save.
  bool get dirty {
    final d = draft;
    final s = saved;
    if (d == null || s == null) return false;
    final secretChanged = switch (d.target) {
      BucketTarget(:final secretAccessKey) => secretAccessKey != null,
      _ => false,
    };
    return secretChanged ||
        d.target != s.target ||
        d.retentionDays != s.retentionDays ||
        d.hubDays != s.hubDays ||
        d.whenFull != s.whenFull ||
        d.keepFreePercent != s.keepFreePercent;
  }

  ClipStorageState copyWith({
    bool? loading,
    StorageTarget? saved,
    StorageTarget? draft,
    bool? busy,
    String? problem,
    bool clearProblem = false,
    AppFailure? failure,
    ClipStorageEffect? effect,
    BucketProvider? provider,
    Storage? disk,
  }) => ClipStorageState(
    loading: loading ?? this.loading,
    saved: saved ?? this.saved,
    draft: draft ?? this.draft,
    busy: busy ?? this.busy,
    problem: clearProblem ? null : (problem ?? this.problem),
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    provider: provider ?? this.provider,
    disk: disk ?? this.disk,
  );

  @override
  List<Object?> get props => [
    loading,
    saved,
    draft,
    busy,
    problem,
    failure,
    effect,
    effectId,
    provider,
    disk,
  ];
}

/// Settings → Clip storage (owner and admins): the hub only, a NAS folder or
/// a bucket (Amazon S3, Cloudflare R2, Backblaze B2, Wasabi or any other S3
/// service), and how long clips are kept.
class ClipStorageCubit extends Cubit<ClipStorageState> {
  ClipStorageCubit(HubRepository hub)
    : _hub = hub,
      super(const ClipStorageState());

  final HubRepository _hub;

  Future<void> load() async {
    final (r, disk) = await (_hub.storageTarget(), _hub.storage()).wait;
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        saved: r.valueOrNull,
        draft: r.valueOrNull,
        failure: r.failureOrNull,
        provider: switch (r.valueOrNull?.target) {
          BucketTarget(:final endpoint) => BucketProvider.of(endpoint),
          _ => null,
        },
        disk: disk.valueOrNull,
      ),
    );
  }

  void _edit(StorageTarget Function(StorageTarget d) change) {
    final d = state.draft;
    if (d == null || state.busy) return;
    emit(state.copyWith(draft: change(d), clearProblem: true));
  }

  void setKind(TargetKind kind) {
    final saved = state.saved?.target;
    _edit((d) {
      final target = switch (kind) {
        TargetKind.hub => const HubTarget(),
        TargetKind.folder =>
          saved is FolderTarget ? saved : const FolderTarget(path: ''),
        TargetKind.bucket =>
          saved is BucketTarget
              ? saved
              : const BucketTarget(
                  endpoint: '',
                  region: 'us-east-1',
                  bucket: '',
                  prefix: '',
                  accessKeyId: '',
                ),
      };
      return d.copyWith(target: target);
    });
    if (state.draft?.target case BucketTarget(:final endpoint)) {
      emit(state.copyWith(provider: BucketProvider.of(endpoint)));
    }
  }

  /// Another S3 service: its region and endpoint start fresh, except when
  /// it's the saved one.
  void setProvider(BucketProvider provider) {
    final t = state.draft?.target;
    if (t is! BucketTarget || state.busy || provider == state.provider) return;
    final saved = state.saved?.target;
    final keep =
        saved is BucketTarget && BucketProvider.of(saved.endpoint) == provider
        ? saved
        : null;
    final region = keep?.region ?? provider.defaultRegion;
    _edit(
      (d) => d.copyWith(
        target: BucketTarget(
          endpoint: keep?.endpoint ?? provider.endpoint(region: region),
          region: region,
          bucket: t.bucket,
          prefix: t.prefix,
          accessKeyId: t.accessKeyId,
          secretAccessKey: t.secretAccessKey,
          hasSecret: t.hasSecret,
        ),
      ),
    );
    emit(state.copyWith(provider: provider));
  }

  void setFolder(String path) =>
      _edit((d) => d.copyWith(target: FolderTarget(path: path.trim())));

  void setBucketField(BucketField field, String value) => _edit((d) {
    final t = d.target;
    if (t is! BucketTarget) return d;
    final v = value.trim();
    final p = state.provider;
    final region = field == BucketField.region ? v : t.region;
    final endpoint = switch (field) {
      BucketField.endpoint => v,
      BucketField.account => p.endpoint(account: v),
      BucketField.region
          when p == BucketProvider.b2 || p == BucketProvider.wasabi =>
        p.endpoint(region: v),
      _ => t.endpoint,
    };
    return d.copyWith(
      target: BucketTarget(
        endpoint: endpoint,
        region: region,
        bucket: field == BucketField.bucket ? v : t.bucket,
        prefix: field == BucketField.prefix ? v : t.prefix,
        accessKeyId: field == BucketField.accessKey ? v : t.accessKeyId,
        secretAccessKey: field == BucketField.secret
            ? (v.isEmpty ? null : v)
            : t.secretAccessKey,
        // A new access key needs its own secret.
        hasSecret:
            t.hasSecret &&
            !(field == BucketField.accessKey && v != t.accessKeyId),
      ),
    );
  });

  void setRetention(int days) => _edit((d) => d.copyWith(retentionDays: days));

  void setHubDays(int days) => _edit((d) => d.copyWith(hubDays: days));

  void setWhenFull(WhenFull w) => _edit((d) => d.copyWith(whenFull: w));

  void setKeepFree(int percent) =>
      _edit((d) => d.copyWith(keepFreePercent: percent));

  /// The hub writes a test file before saving.
  Future<void> save() async {
    final d = state.draft;
    if (d == null || state.busy || !state.dirty || !state.ready) return;
    emit(state.copyWith(busy: true, clearProblem: true));
    final r = await _hub.setStorageTarget(d);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            busy: false,
            saved: value,
            draft: value,
            effect: ClipStorageEffect.saved,
          ),
        );
      case Err(:final failure):
        final unreachable =
            failure.code == 'storage_unreachable' ||
            failure.kind == FailureKind.invalidRequest;
        emit(
          state.copyWith(
            busy: false,
            problem: unreachable ? failure.message : null,
            failure: failure,
            effect: unreachable
                ? ClipStorageEffect.unreachable
                : ClipStorageEffect.failed,
          ),
        );
    }
  }
}
