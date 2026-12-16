/// S3-compatible services the hub can copy clips to. The hub only needs an
/// endpoint and a region (contracts/hub-api.md → Clip storage); these fill
/// them in from what each service's console shows.
enum BucketProvider {
  /// Amazon S3: no endpoint, a region such as `us-east-1`.
  aws,

  /// Cloudflare R2: `https://<account id>.r2.cloudflarestorage.com`,
  /// region `auto`.
  r2,

  /// Backblaze B2: `https://s3.<region>.backblazeb2.com`.
  b2,

  /// Wasabi: `https://s3.<region>.wasabisys.com`.
  wasabi,

  /// Anything else (MinIO, a NAS's S3 app): its own endpoint.
  other;

  /// The service an endpoint belongs to.
  static BucketProvider of(String endpoint) {
    if (endpoint.trim().isEmpty) return aws;
    final host = Uri.tryParse(endpoint.trim())?.host.toLowerCase() ?? '';
    if (host.endsWith('.amazonaws.com')) return aws;
    if (host.endsWith('.r2.cloudflarestorage.com')) return r2;
    if (host.endsWith('.backblazeb2.com')) return b2;
    if (host.endsWith('.wasabisys.com')) return wasabi;
    return other;
  }

  /// The region a new bucket of this service starts with ('' to choose).
  String get defaultRegion => switch (this) {
    aws || wasabi || other => 'us-east-1',
    r2 => 'auto',
    b2 => '',
  };

  /// The endpoint for [region] or an R2 [account], or '' while one is
  /// missing. [other] keeps [custom].
  String endpoint({
    String region = '',
    String account = '',
    String custom = '',
  }) => switch (this) {
    aws => '',
    r2 => account.isEmpty ? '' : 'https://$account.r2.cloudflarestorage.com',
    b2 => region.isEmpty ? '' : 'https://s3.$region.backblazeb2.com',
    wasabi => region.isEmpty ? '' : 'https://s3.$region.wasabisys.com',
    other => custom,
  };

  /// The R2 account id in [endpoint] ('' for other services).
  static String accountOf(String endpoint) {
    if (of(endpoint) != r2) return '';
    return Uri.tryParse(endpoint.trim())?.host.split('.').first ?? '';
  }

  /// Every value the hub needs is there.
  bool ready({required String endpoint, required String region}) =>
      switch (this) {
        aws => region.isNotEmpty,
        r2 || b2 || wasabi || other => endpoint.isNotEmpty,
      };
}
