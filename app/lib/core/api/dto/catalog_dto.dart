import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The hub's brand catalog (`GET /v1/catalog`, contracts/hub-api.md →
/// "Brand presets", ADR 0052): brands, their product lines and the one or
/// two lines the owner reads before adding one. No addresses: the hub
/// fills a preset's stream links itself.

enum PresetKind {
  camera,

  /// A recorder, or a device with several cameras: it takes a channel.
  recorder,
  doorbell;

  static PresetKind parse(Object? v) =>
      PresetKind.values.where((k) => k.name == v).firstOrNull ??
      PresetKind.camera;
}

/// Where a preset's facts come from.
enum Verification {
  unverified,
  community,
  source,
  tested;

  static Verification parse(Object? v) =>
      Verification.values.where((k) => k.name == v).firstOrNull ??
      Verification.unverified;
}

/// How a preset asks for the owner's cloud password, which the camera
/// checks on the home network (Tapo's TP-Link password, ADR 0059).
enum CloudPassword {
  /// Beside the camera's own login (a Tapo Camera Account).
  optional,

  /// Alone: battery cameras and hubs have no login of their own.
  only;

  static CloudPassword? parse(Object? v) =>
      CloudPassword.values.where((k) => k.name == v).firstOrNull;
}

/// A recorder's channels, as its own screens number them.
class ChannelRange extends Equatable {
  const ChannelRange({required this.first, required this.max});

  factory ChannelRange.fromJson(Json j) =>
      ChannelRange(first: asInt(j['first'], 1), max: asInt(j['max'], 1));

  final int first;
  final int max;

  Json toJson() => {'first': first, 'max': max};

  @override
  List<Object?> get props => [first, max];
}

/// How many wrong logins lock the hub out, and for how long.
class Lockout extends Equatable {
  const Lockout({required this.tries, required this.minutes});

  factory Lockout.fromJson(Json j) =>
      Lockout(tries: asInt(j['tries']), minutes: asInt(j['minutes']));

  final int tries;
  final int minutes;

  Json toJson() => {'tries': tries, 'minutes': minutes};

  @override
  List<Object?> get props => [tries, minutes];
}

/// One product line of a brand.
class CatalogPreset extends Equatable {
  const CatalogPreset({
    required this.id,
    required this.line,
    this.kind = PresetKind.camera,
    this.platform,
    this.models,
    this.driver,
    this.link = false,
    this.linkHint,
    this.apiKey = false,
    this.token = false,
    this.signIn = false,
    this.oauth = false,
    this.consent = false,
    this.makerKey = false,
    this.setupCode = false,
    this.noLogin = false,
    this.cloudPassword,
    this.makerCloud,
    this.channels,
    this.defaultUser,
    this.lockout,
    this.setup = const [],
    this.verified = Verification.source,
    this.unlisted,
  });

  factory CatalogPreset.fromJson(Json j) => CatalogPreset(
    id: j['id'] as String,
    line: j['line'] as String,
    kind: PresetKind.parse(j['kind']),
    platform: j['platform'] as String?,
    models: j['models'] as String?,
    driver: j['driver'] as String?,
    link: j['link'] == true,
    linkHint: j['linkHint'] as String?,
    apiKey: j['apiKey'] == true,
    token: j['token'] == true,
    signIn: j['signIn'] == true,
    oauth: j['oauth'] == true,
    consent: j['consent'] == true,
    makerKey: j['makerKey'] == true,
    setupCode: j['setupCode'] == true,
    noLogin: j['noLogin'] == true,
    cloudPassword: CloudPassword.parse(j['cloudPassword']),
    makerCloud: j['makerCloud'] as String?,
    channels: j['channels'] == null
        ? null
        : ChannelRange.fromJson(asJson(j['channels'])),
    defaultUser: j['defaultUser'] as String?,
    lockout: j['lockout'] == null
        ? null
        : Lockout.fromJson(asJson(j['lockout'])),
    setup: asStrings(j['setup']),
    verified: Verification.parse(j['verified']),
    unlisted: j['unlisted'] as String?,
  );

  /// What `POST /v1/cameras` takes as `preset`.
  final String id;
  final String line;
  final PresetKind kind;
  final String? platform;
  final String? models;

  /// A driver of the hub's own adds it (`reolink`): the usual form.
  final String? driver;

  /// Added from the link the maker's app shows.
  final bool link;
  final String? linkHint;

  /// The login is an API key made on the maker's console (UniFi Protect,
  /// ADR 0056): the form asks for the key alone.
  final bool apiKey;

  /// That key is a server's access token (Home Assistant's long-lived
  /// token, ADR 0075): the form asks for the server's address and a token.
  final bool token;

  /// The login is the owner's account in the maker's cloud (Ring, ADR
  /// 0061): its email and password, then the code the account sends.
  final bool signIn;

  /// The login is the owner's own OAuth client and the maker's consent
  /// page (Google Nest, ADR 0064): the project id, the client's id and
  /// secret and the Pub/Sub subscription, then the page the hub names
  /// (`409 maker_consent_needed`) and the address the browser ends on.
  final bool oauth;

  /// The owner signs in on the maker's own page in the phone's browser
  /// (SimpliSafe, ADR 0068): the account's email alone, then the page the
  /// hub names (`409 maker_consent_needed`) and the address it ends on.
  final bool consent;

  /// The sign-in ([signIn]) also asks for the developer API key the
  /// owner made on the maker's console, and its id (Wyze, ADR 0070),
  /// sent as `makerKey`.
  final bool makerKey;

  /// The login is a setup code, typed or scanned: a HomeKit camera's
  /// (`homekit`, ADR 0062: the label's eight digits or its QR code, sent as
  /// `password`) or the one a Matter camera's other app shows when it
  /// shares the camera (`matter`, ADR 0063: sent as `matterCode`); the
  /// [driver] says which.
  final bool setupCode;

  /// The camera takes no login (a GoPro on USB or its own Wi-Fi, ADR 0091;
  /// a Creality printer, ADR 0093): the form asks for its address alone.
  final bool noLogin;

  /// The form asks for the owner's cloud password too, or alone (Tapo,
  /// ADR 0059), sent as `cloudPassword`.
  final CloudPassword? cloudPassword;

  /// The maker whose cloud hands out the keys this camera connects with
  /// (ADR 0060: Xiaomi, eufy): the form asks for that maker's account and
  /// an opt-in, off by default, labelled with this name.
  final String? makerCloud;
  final ChannelRange? channels;
  final String? defaultUser;
  final Lockout? lockout;
  final List<String> setup;
  final Verification verified;
  final String? unlisted;

  Json toJson() => {
    'id': id,
    'line': line,
    'kind': kind.name,
    'platform': ?platform,
    'models': ?models,
    'driver': ?driver,
    if (link) 'link': true,
    'linkHint': ?linkHint,
    if (apiKey) 'apiKey': true,
    if (token) 'token': true,
    if (signIn) 'signIn': true,
    if (oauth) 'oauth': true,
    if (consent) 'consent': true,
    if (makerKey) 'makerKey': true,
    if (setupCode) 'setupCode': true,
    if (noLogin) 'noLogin': true,
    if (cloudPassword != null) 'cloudPassword': cloudPassword!.name,
    'makerCloud': ?makerCloud,
    if (channels != null) 'channels': channels!.toJson(),
    'defaultUser': ?defaultUser,
    if (lockout != null) 'lockout': lockout!.toJson(),
    if (setup.isNotEmpty) 'setup': setup,
    'verified': verified.name,
    'unlisted': ?unlisted,
  };

  @override
  List<Object?> get props => [
    id,
    line,
    kind,
    platform,
    models,
    driver,
    link,
    linkHint,
    apiKey,
    token,
    signIn,
    oauth,
    consent,
    makerKey,
    setupCode,
    noLogin,
    cloudPassword,
    makerCloud,
    channels,
    defaultUser,
    lockout,
    setup,
    verified,
    unlisted,
  ];
}

/// How well a maker's help page matches a brand's steps.
enum GuideConfidence {
  /// The page says what the steps say.
  high,

  /// The page loads but only partly matches.
  medium,

  /// A general page, or none: the steps show without a link.
  low;

  static GuideConfidence parse(Object? v) =>
      GuideConfidence.values.where((k) => k.name == v).firstOrNull ??
      GuideConfidence.low;
}

/// What to do on the camera before adding it ("Get it ready"): a few short
/// lines and the maker's own page for them.
class CatalogReady extends Equatable {
  const CatalogReady({
    required this.steps,
    this.url,
    this.confidence = GuideConfidence.low,
  });

  factory CatalogReady.fromJson(Json j) => CatalogReady(
    steps: asStrings(j['steps']),
    url: j['url'] as String?,
    confidence: GuideConfidence.parse(j['confidence']),
  );

  final List<String> steps;

  /// The maker's page. Open it only through [guide].
  final String? url;
  final GuideConfidence confidence;

  /// The maker's page to open, when it can be trusted: an address, and a
  /// page that matches the steps well or partly. A low match shows none.
  Uri? get guide {
    final u = Uri.tryParse(url?.trim() ?? '');
    if (u == null || u.scheme != 'https' || u.host.isEmpty) return null;
    return confidence == GuideConfidence.low ? null : u;
  }

  Json toJson() => {'steps': steps, 'url': ?url, 'confidence': confidence.name};

  @override
  List<Object?> get props => [steps, url, confidence];
}

/// A brand and its lines.
class CatalogBrand extends Equatable {
  const CatalogBrand({
    required this.name,
    required this.presets,
    this.aliases = const [],
    this.popular,
    this.ready,
  });

  factory CatalogBrand.fromJson(Json j) => CatalogBrand(
    name: j['name'] as String,
    aliases: asStrings(j['aliases']),
    popular: j['popular'] == null ? null : asInt(j['popular']),
    ready: j['ready'] == null
        ? null
        : CatalogReady.fromJson(asJson(j['ready'])),
    presets: asJsonList(j['presets']).map(CatalogPreset.fromJson).toList(),
  );

  final String name;

  /// Other names it's sold under, listed and searched like its own.
  final List<String> aliases;

  /// Its place in the list's Popular section, 1 first. None: A to Z only.
  final int? popular;

  /// What to do on the camera first. None from a hub that predates it.
  final CatalogReady? ready;
  final List<CatalogPreset> presets;

  Json toJson() => {
    'name': name,
    if (aliases.isNotEmpty) 'aliases': aliases,
    'popular': ?popular,
    if (ready != null) 'ready': ready!.toJson(),
    'presets': [for (final p in presets) p.toJson()],
  };

  @override
  List<Object?> get props => [name, aliases, popular, ready, presets];
}

class CatalogResponse extends Equatable {
  const CatalogResponse(this.brands);

  factory CatalogResponse.fromJson(Json j) => CatalogResponse(
    asJsonList(j['brands']).map(CatalogBrand.fromJson).toList(),
  );

  final List<CatalogBrand> brands;

  Json toJson() => {
    'brands': [for (final b in brands) b.toJson()],
  };

  /// One row per name the owner may look for: every brand, and each name
  /// it's sold under (HiWatch opens Hikvision's lines), by name.
  List<BrandName> get names {
    final out = <BrandName>[
      for (final b in brands) ...[
        BrandName(b.name, b),
        for (final a in b.aliases)
          if (a.toLowerCase() != b.name.toLowerCase()) BrandName(a, b),
      ],
    ];
    // An alias that is a brand's own name stays that brand's row only.
    final seen = <String>{};
    final unique = [
      for (final n in out)
        if (seen.add(n.name.toLowerCase())) n,
    ]..sort((a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase()));
    return unique;
  }

  /// The brand a preset belongs to.
  CatalogBrand? brandOf(String presetId) =>
      brands.where((b) => b.presets.any((p) => p.id == presetId)).firstOrNull;

  CatalogPreset? preset(String id) =>
      brands.expand((b) => b.presets).where((p) => p.id == id).firstOrNull;

  @override
  List<Object?> get props => [brands];
}

/// A name in the brand list, and the brand it opens.
class BrandName extends Equatable {
  const BrandName(this.name, this.brand);

  final String name;
  final CatalogBrand brand;

  /// Another maker's name for it (HiWatch for Hikvision): the list says
  /// whose lines it opens. Another form of the brand's own name (Tapo, UniFi
  /// Protect, Anker eufy) isn't.
  bool get isAlias {
    if (name == brand.name) return false;
    Set<String> words(String s) => s
        .toLowerCase()
        .split(RegExp('[^a-z0-9]+'))
        .where((w) => w.length >= 3)
        .toSet();
    return words(name).intersection(words(brand.name)).isEmpty;
  }

  /// Whether [query] finds it: the start of any of its words, case aside.
  bool matches(String query) {
    final q = query.trim().toLowerCase();
    if (q.isEmpty) return true;
    final n = name.toLowerCase();
    if (n.startsWith(q) ||
        n.replaceAll(RegExp('[^a-z0-9]'), '').startsWith(q)) {
      return true;
    }
    return n.split(RegExp('[^a-z0-9]+')).any((w) => w.startsWith(q));
  }

  @override
  List<Object?> get props => [name, brand.name];
}
