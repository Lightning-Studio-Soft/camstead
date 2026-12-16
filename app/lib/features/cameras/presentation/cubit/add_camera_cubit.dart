import 'dart:async';

import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cameras/data/apple_matter.dart';
import 'package:camstead/features/cameras/domain/homekit_setup.dart';
import 'package:camstead/features/cameras/domain/stream_link.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Makers whose sign-in takes the account's email and the code they send,
/// no password (Roborock, ADR 0094): the password field is the camera's
/// pattern there, and may be empty.
const cloudMakersCodeOnly = {'roborock'};

/// `brands`: "Other camera", a searchable list of the hub's brands (ADR
/// 0052). `lines`: a brand with several product lines; choose one.
/// `preset`: the brand's form (its setup line, address, login, channel).
/// `rtsp`: "Paste link", any camera with an RTSP link.
/// `channels`: the address is an NVR or Home Hub; choose its cameras.
/// `signIn`, `code`: a brand added by signing in to its cloud account
/// (Ring, ADR 0061): its email and password, then the code it sends; its
/// cameras come as `channels`.
/// `setupCode`: a Matter camera (ADR 0063): the code its other app shows
/// when it shares the camera, typed or scanned, and its address if known.
/// `homekitCode`: a HomeKit camera (ADR 0062): its setup code, typed or
/// scanned from its label; a bridge's cameras come as `channels`.
/// `oauth`, `consent`: Google Nest (ADR 0064): the owner's own project,
/// OAuth client and Pub/Sub subscription, then Google's consent page in
/// the phone's browser and the address it ended on; the shared devices
/// come as `channels`. SimpliSafe (ADR 0068) signs in on its own page:
/// `signIn` asks for the email alone, then `consent`.
enum AddStep {
  discovering,
  choose,
  credentials,
  channels,
  brands,
  lines,
  preset,
  signIn,
  code,
  setupCode,
  homekitCode,
  oauth,
  consent,
  rtsp,
  adding,
  done,
}

class AddCameraState extends Equatable {
  const AddCameraState({
    this.step = AddStep.discovering,
    this.devices = const [],
    this.host,
    this.brand,
    this.suggestedName,
    this.failure,
    this.camera,
    this.device,
    this.selected = const {},
    this.added = const [],
    this.failed = 0,
    this.claim,
    this.claimId = 0,
    this.factoryLogin = false,
    this.catalog,
    this.catalogFailure,
    this.query = '',
    this.catalogBrand,
    this.brandLabel,
    this.preset,
    this.foundPreset,
    this.codeSentTo,
    this.deviceId,
    this.inAppleHome = false,
    this.consentUrl,
    this.appleMatter,
  });

  final AddStep step;
  final List<DiscoveredDevice> devices;

  /// The camera being added.
  final String? host;

  /// Its brand when discovery said (`reolink`, `onvif`, an external driver's);
  /// null: the hub works it out from the address.
  final String? brand;
  final String? suggestedName;

  /// Why the last step failed (shown inline; discovery and adding).
  final AppFailure? failure;

  /// The first camera added (the only one, unless several channels were).
  final Camera? camera;

  /// The NVR or Home Hub at [host]: its cameras, to choose from.
  final DeviceChannels? device;

  /// Channels chosen in the picker.
  final Set<int> selected;

  /// Every camera this flow added (an NVR's chosen channels).
  final List<Camera> added;

  /// Chosen channels that couldn't be added.
  final int failed;

  /// The camera belongs to another home (`409 claimed`, contracts/homes.md
  /// §3): ask to join, or take it over after a reset.
  final ClaimDetail? claim;

  /// Bumped for each new [claim] (the screen shows its sheet once).
  final int claimId;

  /// The camera was added with its factory login (no password): the owner
  /// is offered "Secure this camera" (2026-10-17, ADR 0041).
  final bool factoryLogin;

  /// The hub's brand presets, once read (ADR 0052).
  final CatalogResponse? catalog;

  /// Why they couldn't be read (an older hub: Paste link still works).
  final AppFailure? catalogFailure;

  /// What the owner typed to find a brand.
  final String query;

  /// The brand chosen, and the name it was chosen by (an OEM's, HiWatch).
  final CatalogBrand? catalogBrand;
  final String? brandLabel;

  /// The product line being added.
  final CatalogPreset? preset;

  /// The preset discovery matched for a camera that asks for its login
  /// (an ONVIF camera's, `tapo`): the form's hints, nothing else.
  final String? foundPreset;

  /// A camera whose login is the Camera Account made in its maker's app,
  /// never `admin` (a Tapo: Advanced → Camera Account).
  bool get cameraAccount => _cameraAccount.contains(foundPreset);
  static const _cameraAccount = {'tapo', 'tapo-dual-lens', 'tapo-doorbell'};

  /// Where the cloud account sent its code (`maker_code_needed`'s
  /// `sentTo`, ADR 0061), on the `code` step.
  final String? codeSentTo;

  /// The HomeKit accessory being added (ADR 0062): its pairing id from
  /// discovery, sent as the user name; null when added by address.
  final String? deviceId;

  /// Discovery says the HomeKit accessory is in Apple Home still.
  final bool inAppleHome;

  /// Google's consent page to open on the `consent` step
  /// (`maker_consent_needed`'s `url`, ADR 0064).
  final String? consentUrl;

  /// iOS: whether this iPhone pairs Matter through Apple's sheet (ADR
  /// 0102), once asked; null until then, and on Android.
  final AppleMatterSupport? appleMatter;

  /// The maker's account the `signIn` and `code` steps sign in to (`ring`).
  String get cloudMaker => preset?.driver ?? '';

  /// Discovered cameras not on the hub yet.
  List<DiscoveredDevice> get newDevices =>
      devices.where((d) => !d.added).toList();

  /// The device's channels that can be added now.
  List<DeviceChannel> get addable =>
      device?.channels.where((c) => c.addable).toList() ?? const [];

  /// The brand list for [query].
  List<BrandName> get brandNames =>
      catalog?.names.where((n) => n.matches(query)).toList() ?? const [];

  AddCameraState copyWith({
    AddStep? step,
    List<DiscoveredDevice>? devices,
    String? host,
    bool clearHost = false,
    String? brand,
    bool clearBrand = false,
    String? suggestedName,
    bool clearName = false,
    AppFailure? failure,
    bool clearFailure = false,
    Camera? camera,
    DeviceChannels? device,
    bool clearDevice = false,
    Set<int>? selected,
    List<Camera>? added,
    int? failed,
    ClaimDetail? claim,
    bool clearClaim = false,
    bool? factoryLogin,
    CatalogResponse? catalog,
    AppFailure? catalogFailure,
    bool clearCatalogFailure = false,
    String? query,
    CatalogBrand? catalogBrand,
    String? brandLabel,
    CatalogPreset? preset,
    bool clearPreset = false,
    String? foundPreset,
    bool clearFoundPreset = false,
    String? codeSentTo,
    String? deviceId,
    bool clearDeviceId = false,
    bool? inAppleHome,
    String? consentUrl,
    AppleMatterSupport? appleMatter,
  }) => AddCameraState(
    step: step ?? this.step,
    devices: devices ?? this.devices,
    host: clearHost ? null : (host ?? this.host),
    brand: clearBrand ? null : (brand ?? this.brand),
    suggestedName: clearName ? null : (suggestedName ?? this.suggestedName),
    failure: clearFailure ? null : (failure ?? this.failure),
    camera: camera ?? this.camera,
    device: clearDevice ? null : (device ?? this.device),
    selected: clearDevice ? const {} : (selected ?? this.selected),
    added: added ?? this.added,
    failed: failed ?? this.failed,
    claim: clearClaim ? null : (claim ?? this.claim),
    claimId: claim == null ? claimId : claimId + 1,
    factoryLogin: factoryLogin ?? this.factoryLogin,
    catalog: catalog ?? this.catalog,
    catalogFailure: clearCatalogFailure
        ? null
        : (catalogFailure ?? this.catalogFailure),
    query: query ?? this.query,
    catalogBrand: clearPreset ? null : (catalogBrand ?? this.catalogBrand),
    brandLabel: clearPreset ? null : (brandLabel ?? this.brandLabel),
    preset: clearPreset ? null : (preset ?? this.preset),
    foundPreset: clearPreset || clearFoundPreset
        ? null
        : (foundPreset ?? this.foundPreset),
    codeSentTo: codeSentTo ?? this.codeSentTo,
    deviceId: clearDeviceId ? null : (deviceId ?? this.deviceId),
    inAppleHome: inAppleHome ?? this.inAppleHome,
    consentUrl: consentUrl ?? this.consentUrl,
    appleMatter: appleMatter ?? this.appleMatter,
  );

  @override
  List<Object?> get props => [
    step,
    devices,
    host,
    brand,
    suggestedName,
    failure,
    camera,
    device,
    selected,
    added,
    failed,
    claim,
    claimId,
    factoryLogin,
    catalog,
    catalogFailure,
    query,
    catalogBrand,
    brandLabel,
    preset,
    foundPreset,
    codeSentTo,
    deviceId,
    inAppleHome,
    consentUrl,
    appleMatter,
  ];
}

/// Owner's "Add camera": scan the network → pick (or type an address) →
/// camera password → adding → done. An NVR or Home Hub answers with its
/// cameras (`choose_channel`): choose some, and each becomes a camera.
/// "Other camera" → its brand (ADR 0052) → the brand's form, or a pasted
/// link for anything else.
class AddCameraCubit extends Cubit<AddCameraState> {
  AddCameraCubit(this._hub, {this.apple, this.phoneHub = false})
    : super(const AddCameraState());

  final HubRepository _hub;

  /// iOS: Matter pairs through Apple's MatterSupport sheet (ADR 0102, App
  /// Store guideline 2.5.17), not a typed or scanned code. Null on
  /// Android, which keeps the code field (ADR 0063).
  final AppleMatter? apple;

  /// [_hub] is the hub inside this app. On iOS it has no Matter (ADR
  /// 0102): its catalog leaves Matter out, so the brand list gets it back
  /// to say that Matter needs a hub on iPhone.
  final bool phoneHub;

  /// Whether the Matter step is Apple's sheet.
  bool get pairsWithApple => apple != null;

  /// The hub it adds to ("Secure this camera" on the done step).
  HubRepository get hub => _hub;

  /// The NVR's login, kept here (never in the state) to add each channel.
  AddCameraRequest? _login;

  /// The driver each channel goes to when the listing came from a preset
  /// that names one (a UniFi console's cameras, ADR 0056).
  String? _loginBrand;

  /// The last camera asked for, to take it over after a reset.
  AddCameraRequest? _last;

  /// What the stream-link form last sent (its password: [passwordToRefill]),
  /// so the form comes back filled in when the hub refuses the camera: the
  /// form is built again after the adding step.
  ({String mainUrl, String subUrl, String username, String name})? rtspDraft;

  /// The password a form last sent: see [passwordToRefill].
  String _typedPassword = '';

  /// One rule for every add-camera form after a failed add (2026-12-05):
  /// everything typed stays, and the password too when the failure wasn't
  /// about it (offline, a timeout); blank when the camera refused the login.
  String get passwordToRefill =>
      state.failure?.code == authFailed ? '' : _typedPassword;

  /// The camera refused the login.
  static const authFailed = 'camera_auth_failed';

  /// The login last tried for the camera at [host], if any: the password
  /// step shows it again after a failure instead of starting blank.
  AddCameraRequest? lastTriedFor(String? host) =>
      host != null && _last?.host == host ? _last : null;

  /// A cloud account's sign-in (Ring, ADR 0061), kept here (never in the
  /// state) to send again with the code the account sends.
  AddCameraRequest? _signIn;

  /// The maker-account sign-in last sent for the brand on screen, so its
  /// form comes back filled in after a failure (the add-camera forms' one
  /// rule, 2026-12-05): the email, the key's id and the opt-in always; the
  /// password and API key through [passwordToRefill] and [makerKeyToRefill].
  AddCameraRequest? get signInDraft {
    final s = _signIn;
    return s != null && s.oauth == null && s.preset == state.preset?.id
        ? s
        : null;
  }

  /// The API key beside a maker sign-in (Wyze), under the password's rule:
  /// blank when the maker refused the login.
  String get makerKeyToRefill => state.failure?.code == authFailed
      ? ''
      : signInDraft?.makerKey?.apiKey ?? '';

  /// Hosts whose factory login was already tried ([tryFactoryLogin]).
  final _triedFactory = <String>{};

  /// What the brand's form last sent but its password, to fill it in again
  /// after a failure; `makerCloud` is the owner's opt-in to the maker's
  /// servers (ADR 0060).
  ({
    String address,
    String username,
    int? channel,
    String name,
    bool makerCloud,
  })?
  presetInput;

  /// What a scan elsewhere found (the empty Cameras home), without
  /// scanning again.
  void showFound(List<DiscoveredDevice> devices) => emit(
    state.copyWith(step: AddStep.choose, devices: devices, clearFailure: true),
  );

  Future<void> discover() async {
    emit(state.copyWith(step: AddStep.discovering, clearFailure: true));
    final r = await _hub.discover();
    if (isClosed) return;
    emit(
      r.when(
        ok: (devices) => state.copyWith(step: AddStep.choose, devices: devices),
        err: (f) => state.copyWith(step: AddStep.choose, failure: f),
      ),
    );
  }

  /// A discovered camera. Reolink and ONVIF cameras ask for their login
  /// (an ONVIF camera's brand is named); one only its fingerprints found
  /// opens its brand's form, or the brand list when no brand fits.
  Future<void> pick(DiscoveredDevice device) async {
    // A HomeKit camera (ADR 0062): its setup code, not a login.
    if (device.homekit) {
      emit(
        state.copyWith(
          step: AddStep.homekitCode,
          host: device.host,
          brand: 'homekit',
          suggestedName: device.name,
          clearName: device.name == null,
          deviceId: device.deviceId,
          clearDeviceId: device.deviceId == null,
          inAppleHome: device.paired ?? false,
          clearFailure: true,
          clearPreset: true,
        ),
      );
      return;
    }
    final byPreset =
        device.brand != 'reolink' &&
        device.brand != 'onvif' &&
        (device.preset != null || device.brand == 'rtsp');
    if (!byPreset) {
      emit(
        state.copyWith(
          step: AddStep.credentials,
          host: device.host,
          brand: device.brand,
          suggestedName: device.name,
          clearName: device.name == null,
          clearFailure: true,
          brandLabel: device.brandName,
          foundPreset: device.preset,
          clearFoundPreset: device.preset == null,
        ),
      );
      return;
    }
    presetInput = null;
    emit(
      state.copyWith(
        host: device.host,
        clearBrand: true,
        clearName: true,
        clearFailure: true,
        clearPreset: true,
        query: '',
      ),
    );
    final catalog = await _loadCatalog();
    if (isClosed) return;
    final preset = device.preset == null
        ? null
        : catalog?.preset(device.preset!);
    final brand = preset == null ? null : catalog!.brandOf(preset.id);
    if (preset == null || brand == null) {
      emit(state.copyWith(step: AddStep.brands));
      return;
    }
    emit(
      state.copyWith(
        step: AddStep.preset,
        catalogBrand: brand,
        brandLabel: device.brandName ?? brand.name,
        preset: preset,
      ),
    );
  }

  /// The brand of the preset discovery matched ([AddCameraState.foundPreset]),
  /// for its "Get it ready" lines; null when the hub has no catalog.
  Future<BrandName?> foundBrand() async {
    final id = state.foundPreset;
    if (id == null) return null;
    final brand = (await _loadCatalog())?.brandOf(id);
    return brand == null ? null : BrandName(brand.name, brand);
  }

  /// New camera joined the Wi-Fi and added it: show it as done.
  void showAdded(Camera camera) => emit(
    state.copyWith(
      step: AddStep.done,
      camera: camera,
      added: [camera],
      clearFailure: true,
    ),
  );

  /// A typed address. Returns false when it isn't one.
  bool manual(String host) {
    final a = HubAddress.tryParse(host);
    if (a == null) return false;
    emit(
      state.copyWith(
        step: AddStep.credentials,
        host: _withTypedPort(host.trim(), a),
        clearBrand: true,
        clearName: true,
        clearFailure: true,
        clearPreset: true,
      ),
    );
    return true;
  }

  /// The address as the hub gets it: with the port when one was typed (a
  /// camera's ONVIF or web port, `192.168.1.20:8000`, where the hub then
  /// looks for each brand), else the bare host (each brand's own ports).
  /// Until 2026-12 the port was dropped, so such a camera read Offline.
  static String _withTypedPort(String typed, HubAddress a) {
    final hasPort = typed.startsWith('[')
        ? typed.contains(']:')
        : ':'.allMatches(typed).length == 1;
    if (!hasPort) return a.host;
    return a.host.contains(':')
        ? '[${a.host}]:${a.port}'
        : '${a.host}:${a.port}';
  }

  Future<void> submit({
    required String username,
    required String password,
    String? name,
  }) async {
    final host = state.host;
    if (host == null) return;
    emit(
      state.copyWith(
        step: AddStep.adding,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    final request = AddCameraRequest(
      host: host,
      username: username.trim().isEmpty ? 'admin' : username.trim(),
      password: password,
      name: name == null || name.trim().isEmpty ? null : name.trim(),
      brand: state.brand,
    );
    _typedPassword = password;
    _last = request;
    await _add(request);
  }

  /// A Reolink, or a typed address: its factory login first (admin with no
  /// password, what a reset camera has). Added at once when the camera takes
  /// it; when it refuses, the password step stays, with nothing shown as
  /// wrong. Once per camera: a wrong login counts toward its lockout.
  Future<void> tryFactoryLogin() async {
    final host = state.host;
    if (host == null || state.step != AddStep.credentials) return;
    if (state.brand != null && state.brand != 'reolink') return;
    if (!_triedFactory.add(host)) return;
    emit(
      state.copyWith(
        step: AddStep.adding,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    final request = AddCameraRequest(
      host: host,
      username: 'admin',
      password: '',
      brand: state.brand,
    );
    _last = request;
    await _add(request, quietAuth: true);
  }

  /// After a factory reset: adds the camera claimed by another home again,
  /// as `takeOver` with its factory login (`admin` and no password unless
  /// one is given). `409 not_reset` means it wasn't reset.
  Future<void> takeOver({
    String username = 'admin',
    String password = '',
  }) async {
    final last = _last;
    if (last == null) return;
    emit(
      state.copyWith(
        step: AddStep.adding,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    await _add(
      last.asTakeOver(
        username: username.trim().isEmpty ? 'admin' : username.trim(),
        password: password,
      ),
      back: last.preset == null ? AddStep.credentials : AddStep.preset,
    );
  }

  /// Adds [request]; a failure goes [back] to the step it came from.
  Future<void> _add(
    AddCameraRequest request, {
    bool quietAuth = false,
    AddStep back = AddStep.credentials,
  }) async {
    final r = await _hub.addCamera(request);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        _last = null;
        emit(
          state.copyWith(
            step: AddStep.done,
            camera: value,
            added: [value],
            // Its factory login: the owner can let the hub set a strong one.
            factoryLogin:
                request.password.isEmpty &&
                value.capabilities.admin.users &&
                _hub.role == HubRole.owner,
          ),
        );
      case Err(:final failure)
          when failure.code == 'claimed' && failure.detail is ClaimDetail:
        emit(state.copyWith(step: back, claim: failure.detail! as ClaimDetail));
      // The cloud account sent a code (Ring's two-step sign-in, ADR 0061):
      // its own step. ADR 0060's makers ask on their form (below).
      case Err(:final failure)
          when failure.code == MakerCodeNeeded.code &&
              (back == AddStep.signIn || back == AddStep.code):
        emit(
          state.copyWith(
            step: AddStep.code,
            codeSentTo: switch (failure.detail) {
              MakerCodeNeeded(:final sentTo) => sentTo,
              _ => null,
            },
            clearFailure: true,
          ),
        );
      // A refused email or password while sending the code: back to them.
      case Err(:final failure)
          when back == AddStep.code && failure.code == 'camera_auth_failed':
        emit(state.copyWith(step: AddStep.signIn, failure: failure));
      // Google Nest (ADR 0064): Google's consent page, in the browser;
      // SimpliSafe's sign-in page after its email (ADR 0068).
      case Err(:final failure)
          when failure.code == MakerConsentNeeded.code &&
              (back == AddStep.oauth ||
                  back == AddStep.consent ||
                  (back == AddStep.signIn && (state.preset?.consent ?? false))):
        emit(
          state.copyWith(
            step: AddStep.consent,
            consentUrl: switch (failure.detail) {
              MakerConsentNeeded(:final url) => url,
              _ => null,
            },
            clearFailure: true,
          ),
        );
      // Google refused the OAuth client when the code came: back to it.
      case Err(:final failure)
          when back == AddStep.consent && failure.code == 'camera_auth_failed':
        emit(state.copyWith(step: _signInStep, failure: failure));
      case Err(:final failure)
          when failure.code == 'choose_channel' &&
              failure.detail is DeviceChannels:
        final device = failure.detail! as DeviceChannels;
        _signIn = null;
        _login = request;
        _loginBrand = request.preset == null ? null : state.preset?.driver;
        emit(
          state.copyWith(
            step: AddStep.channels,
            device: device,
            // Every camera that can be added, to start with.
            selected: {
              for (final c in device.channels)
                if (c.addable) c.channel,
            },
          ),
        );
      // The factory login refused: ask for the password, nothing wrong yet.
      case Err(:final failure)
          when quietAuth && failure.code == 'camera_auth_failed':
        emit(state.copyWith(step: back, clearFailure: true));
      case Err(:final failure):
        emit(state.copyWith(step: back, failure: failure));
    }
  }

  /// Choose or unchoose one of the device's cameras.
  void toggle(int channel) {
    if (!state.addable.any((c) => c.channel == channel)) return;
    final selected = {...state.selected};
    if (!selected.remove(channel)) selected.add(channel);
    emit(state.copyWith(selected: selected, clearFailure: true));
  }

  /// Every camera that can be added, or none when they all are chosen.
  void toggleAll() {
    final all = {for (final c in state.addable) c.channel};
    final everything = state.selected.containsAll(all);
    emit(
      state.copyWith(selected: everything ? <int>{} : all, clearFailure: true),
    );
  }

  /// Adds each chosen channel as a camera, one after another (the device
  /// shares one login among them).
  Future<void> addChannels() async {
    final login = _login;
    final device = state.device;
    if (login == null || device == null || state.selected.isEmpty) return;
    final chosen = device.channels
        .where((c) => state.selected.contains(c.channel) && c.addable)
        .toList();
    emit(state.copyWith(step: AddStep.adding, clearFailure: true));
    final added = <Camera>[];
    AppFailure? firstFailure;
    var failed = 0;
    for (final c in chosen) {
      final r = await _hub.addCamera(
        login.forChannel(c.channel, brand: _loginBrand),
      );
      if (isClosed) return;
      switch (r) {
        case Ok(:final value):
          added.add(value);
        // Added meanwhile (another phone): nothing to do.
        case Err(:final failure) when failure.code == 'already_added':
          break;
        case Err(:final failure):
          failed++;
          firstFailure ??= failure;
      }
    }
    if (added.isEmpty && firstFailure != null) {
      emit(state.copyWith(step: AddStep.channels, failure: firstFailure));
      return;
    }
    _login = null;
    emit(
      state.copyWith(
        step: AddStep.done,
        camera: added.firstOrNull,
        added: added,
        failed: failed,
      ),
    );
  }

  // ---------------------------------------------------------------- brands

  /// "Other camera": the brand list (an address typed or found stays the
  /// one the brand's form starts with).
  Future<void> other() async {
    emit(
      state.copyWith(
        step: AddStep.brands,
        query: '',
        clearFailure: true,
        clearPreset: true,
      ),
    );
    await _loadCatalog();
  }

  Future<CatalogResponse?> _loadCatalog() async {
    if (state.catalog != null) return state.catalog;
    final r = await _hub.catalog();
    if (isClosed) return null;
    switch (r) {
      case Ok(value: final hubs):
        final value = _withMatterOnPhone(hubs);
        emit(state.copyWith(catalog: value, clearCatalogFailure: true));
        return value;
      case Err(:final failure):
        emit(state.copyWith(catalogFailure: failure));
        return null;
    }
  }

  /// Read the brands again after a failure.
  Future<void> retryCatalog() async {
    emit(state.copyWith(clearCatalogFailure: true));
    await _loadCatalog();
  }

  void search(String query) => emit(state.copyWith(query: query));

  /// A brand from the list: its form, or its lines when it has several.
  void chooseBrand(BrandName name) {
    final brand = name.brand;
    if (brand.presets.length == 1) {
      choosePreset(brand.presets.single, brand: brand, label: name.name);
      return;
    }
    emit(
      state.copyWith(
        step: AddStep.lines,
        catalogBrand: brand,
        brandLabel: name.name,
        clearFailure: true,
      ),
    );
  }

  /// A product line. Reolink's goes to the usual login step; any other
  /// driver's (an API key, ADR 0056; the TP-Link password, ADR 0059; the
  /// maker's account, ADR 0060; a server or a LAN protocol, ADR 0074 to
  /// 0081) to the brand's form, which asks for its login.
  void choosePreset(
    CatalogPreset preset, {
    CatalogBrand? brand,
    String? label,
  }) {
    final b = brand ?? state.catalogBrand;
    presetInput = null;
    // A HomeKit camera (ADR 0062): its address and setup code.
    if (preset.setupCode && preset.driver == 'homekit') {
      emit(
        state.copyWith(
          step: AddStep.homekitCode,
          brand: 'homekit',
          catalogBrand: b,
          brandLabel: label ?? state.brandLabel ?? b?.name,
          preset: preset,
          clearDeviceId: true,
          inAppleHome: false,
          clearFailure: true,
        ),
      );
      return;
    }
    // A Matter camera (ADR 0063): the setup code its other app shares; on
    // iOS, Apple's sheet (ADR 0102).
    if (preset.setupCode) {
      emit(
        state.copyWith(
          step: AddStep.setupCode,
          catalogBrand: b,
          brandLabel: label ?? state.brandLabel ?? b?.name,
          preset: preset,
          clearFailure: true,
        ),
      );
      if (apple != null && state.appleMatter == null) {
        unawaited(_askAppleMatter());
      }
      return;
    }
    // The maker's cloud account (Ring, ADR 0061): sign in to it; Google
    // Nest's own project and client (ADR 0064).
    if (preset.signIn || preset.oauth || preset.consent) {
      emit(
        state.copyWith(
          step: preset.oauth ? AddStep.oauth : AddStep.signIn,
          catalogBrand: b,
          brandLabel: label ?? state.brandLabel ?? b?.name,
          preset: preset,
          clearFailure: true,
        ),
      );
      return;
    }
    // Reolink's own preset: the usual login step. Every other driver's
    // keeps the brand's form, with its setup line and its own login (an
    // API key, ADR 0056; the TP-Link password, ADR 0059; the maker's
    // account, ADR 0060; a server's address and login, ADR 0074; a Kasa
    // camera's, a DoorBird's, an ESeeCloud recorder's, ADR 0079 to 0081).
    if (preset.driver == 'reolink') {
      emit(
        state.copyWith(
          step: state.host == null ? AddStep.choose : AddStep.credentials,
          brand: preset.driver,
          clearPreset: true,
          clearFailure: true,
        ),
      );
      return;
    }
    emit(
      state.copyWith(
        step: AddStep.preset,
        catalogBrand: b,
        brandLabel: label ?? state.brandLabel ?? b?.name,
        preset: preset,
        clearFailure: true,
      ),
    );
  }

  /// Adds the camera with the chosen preset. [address] is its address
  /// (`host` or `host:port`); a link preset takes the pasted [link]
  /// instead, and a login inside it moves to the login. [cloudPassword]:
  /// Tapo's TP-Link password (ADR 0059), beside the login or alone. A
  /// preset whose keys come from its maker's cloud (ADR 0060) takes the
  /// maker account's login and is sent only with [makerCloud], the owner's
  /// opt-in: off, nothing leaves the phone.
  Future<void> submitPreset({
    required String username,
    required String password,
    String address = '',
    String link = '',
    int? channel,
    String? name,
    String cloudPassword = '',
    bool makerCloud = false,
    String? country,
  }) async {
    final preset = state.preset;
    if (preset == null) return;
    presetInput = (
      address: preset.link ? '' : address.trim(),
      username: username.trim(),
      channel: channel,
      name: name?.trim() ?? '',
      makerCloud: makerCloud,
    );
    var user = username.trim();
    var pass = password;
    _typedPassword = password;
    String host;
    String? mainUrl;
    if (preset.link) {
      if (!isRtspUrl(link)) {
        emit(state.copyWith(failure: _badUrl));
        return;
      }
      final split = splitLink(link);
      mainUrl = split.url;
      host = '';
      if (split.hadLogin && pass.isEmpty) {
        user = split.username ?? user;
        pass = split.password ?? '';
      }
    } else {
      final a = cameraAddress(address);
      if (a == null) {
        emit(state.copyWith(failure: _badAddress));
        return;
      }
      host = a;
    }
    // The maker's account (ADR 0060): both halves, and the opt-in.
    final maker = preset.makerCloud != null;
    if (maker) {
      if (user.isEmpty || pass.isEmpty) {
        emit(state.copyWith(failure: _noAccount));
        return;
      }
      if (!makerCloud) {
        emit(state.copyWith(failure: _makerCloudOff));
        return;
      }
    }
    // A console's API key (UniFi Protect, ADR 0056): the key is the login.
    if (preset.apiKey) {
      pass = pass.trim();
      if (pass.isEmpty) {
        emit(state.copyWith(failure: _noKey));
        return;
      }
      user = _apiKeyUser;
    }
    // The TP-Link password (ADR 0059): alone for battery cameras and hubs,
    // whose login it is; beside a Camera Account otherwise.
    final cloud = preset.cloudPassword == null ? '' : cloudPassword;
    if (preset.cloudPassword == CloudPassword.only) {
      if (cloud.isEmpty) {
        emit(state.copyWith(failure: _noCloudPassword));
        return;
      }
      user = 'admin';
      pass = '';
    }
    final range = preset.channels;
    // A recorder's channel; a camera on its own takes none.
    final ch = range == null ? null : channel ?? range.first;
    if (range != null && ch != null && (ch < range.first || ch > range.max)) {
      emit(state.copyWith(failure: _badChannel));
      return;
    }
    emit(
      state.copyWith(
        step: AddStep.adding,
        host: host.isEmpty ? Uri.tryParse(mainUrl ?? '')?.host : host,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    final request = AddCameraRequest.preset(
      preset: preset.id,
      host: host,
      // The hub needs a user name; a camera without logins takes any. One
      // that takes no login at all gets none (ADR 0091, 0093).
      username: preset.noLogin
          ? ''
          : user.isEmpty
          ? (preset.defaultUser ?? 'admin')
          : user,
      password: preset.noLogin ? '' : pass,
      channel: ch,
      mainUrl: mainUrl,
      name: name == null || name.trim().isEmpty ? null : name.trim(),
      cloudPassword: cloud.isEmpty ? null : cloud,
      makerCloud: maker && makerCloud,
      // The account's country (eufy routes accounts by it).
      country: maker ? country : null,
    );
    _last = request;
    await _add(request, back: AddStep.preset);
  }

  /// Signs in to the preset's cloud account (Ring, ADR 0061) with its
  /// [email] and [password]: the account sends a code (the `code` step),
  /// then its cameras are listed to choose from. A Wyze sign-in (ADR
  /// 0070, the preset's `makerKey`) carries the developer [key] too.
  Future<void> submitSignIn({
    required String email,
    required String password,
    MakerApiKey? key,
    bool makerCloud = false,
  }) async {
    final preset = state.preset;
    if (preset == null || !(preset.signIn || preset.consent)) return;
    final e = email.trim();
    if (e.isEmpty) {
      emit(state.copyWith(failure: noEmail));
      return;
    }
    // SimpliSafe (ADR 0068): the password goes only to SimpliSafe's page.
    // Roborock (ADR 0094) signs in with its emailed code: the field is the
    // camera's pattern, which may be empty.
    if (password.isEmpty &&
        !preset.consent &&
        !cloudMakersCodeOnly.contains(preset.driver)) {
      emit(state.copyWith(failure: noPassword));
      return;
    }
    final k = key == null
        ? null
        : MakerApiKey(keyId: key.keyId.trim(), apiKey: key.apiKey.trim());
    if (preset.makerKey && (k == null || k.keyId.isEmpty || k.apiKey.isEmpty)) {
      emit(state.copyWith(failure: noKey));
      return;
    }
    // Vivint's opt-in (ADR 0060, 0072): off, nothing leaves the phone.
    final optIn = preset.makerCloud != null;
    if (optIn && !makerCloud) {
      emit(state.copyWith(failure: _makerCloudOff));
      return;
    }
    _typedPassword = preset.consent ? '' : password;
    final request = AddCameraRequest.preset(
      preset: preset.id,
      host: '',
      username: e,
      password: preset.consent ? '' : password,
      makerKey: preset.makerKey ? k : null,
      makerCloud: optIn,
    );
    _signIn = request;
    _last = request;
    emit(
      state.copyWith(
        step: AddStep.adding,
        clearHost: true,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    await _add(request, back: AddStep.signIn);
  }

  /// The code the account sent ([submitSignIn] answered with the `code`
  /// step): the same sign-in again, with it.
  Future<void> submitCode(String code) async {
    final signIn = _signIn;
    final c = code.trim();
    if (signIn == null || c.isEmpty) return;
    emit(state.copyWith(step: AddStep.adding, clearFailure: true));
    await _add(signIn.withMakerCode(c), back: AddStep.code);
  }

  /// Google Nest (ADR 0064): the owner's Device Access [project], their
  /// OAuth client's [clientId] and [secret], and the Pub/Sub
  /// [subscription] the events come on (none: no events). The hub answers
  /// with Google's consent page (the `consent` step).
  Future<void> submitOAuth({
    required String project,
    required String clientId,
    required String secret,
    required String subscription,
  }) async {
    final preset = state.preset;
    if (preset == null || !preset.oauth) return;
    final p = project.trim();
    final c = clientId.trim();
    final s = subscription.trim();
    final missing = p.isEmpty
        ? noProject
        : c.isEmpty
        ? noClient
        : secret.trim().isEmpty
        ? noSecret
        : s.isNotEmpty &&
              !RegExp(r'^projects/[^/\s]+/subscriptions/[^/\s]+$').hasMatch(s)
        ? badSubscription
        : null;
    if (missing != null) {
      emit(state.copyWith(failure: missing));
      return;
    }
    final request = AddCameraRequest.preset(
      preset: preset.id,
      host: '',
      username: p,
      password: secret.trim(),
      oauth: OAuthSignIn(clientId: c, subscription: s.isEmpty ? null : s),
    );
    _signIn = request;
    _last = request;
    emit(
      state.copyWith(
        step: AddStep.adding,
        clearHost: true,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    await _add(request, back: AddStep.oauth);
  }

  /// What the browser ended on after Google's consent page ([pasted]: the
  /// address, or the code alone): the same sign-in again, with it.
  Future<void> submitConsent(String pasted) async {
    final signIn = _signIn;
    final p = pasted.trim();
    if (signIn == null) return;
    if (p.isEmpty) {
      emit(state.copyWith(failure: noAddress));
      return;
    }
    emit(state.copyWith(step: AddStep.adding, clearFailure: true));
    await _add(signIn.withOAuthCode(p), back: AddStep.consent);
  }

  /// A Matter camera (ADR 0063): its setup code ([code]: 11 or 21 digits,
  /// or the QR code's `MT:` text) and, when the owner knows it, its
  /// [address]; without one the hub looks for it by the code on the home
  /// network. The code goes only in the request, never in the state.
  Future<void> submitSetupCode({
    required String code,
    String address = '',
    String? name,
  }) async {
    final preset = state.preset;
    if (preset == null || !preset.setupCode) return;
    final c = setupCodeText(code);
    if (c == null) {
      emit(state.copyWith(failure: badSetupCode));
      return;
    }
    var host = '';
    if (address.trim().isNotEmpty) {
      final a = cameraAddress(address);
      if (a == null) {
        emit(state.copyWith(failure: _badAddress));
        return;
      }
      host = a;
    }
    emit(
      state.copyWith(
        step: AddStep.adding,
        host: host,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    final request = AddCameraRequest.preset(
      preset: preset.id,
      host: host,
      username: '',
      password: '',
      name: name == null || name.trim().isEmpty ? null : name.trim(),
      matterCode: c,
    );
    _last = request;
    await _add(request, back: AddStep.setupCode);
  }

  Future<void> _askAppleMatter() async {
    // The hub inside the iPhone app can't take a Matter camera (ADR 0102):
    // nothing to ask Apple.
    final s = phoneHub ? AppleMatterSupport.needsHub : await apple!.support();
    if (isClosed) return;
    emit(state.copyWith(appleMatter: s));
  }

  /// On iOS the hub inside the app has no Matter driver, so its catalog
  /// has no Matter brand (the hub lists only presets it has a driver for).
  /// The list shows it anyway, from the catalog's own entry as the app
  /// keeps it ([demoCatalog]), so that the owner learns Matter needs a hub
  /// instead of finding nothing.
  CatalogResponse _withMatterOnPhone(CatalogResponse c) {
    if (apple == null || !phoneHub) return c;
    if (c.brands.any((b) => b.presets.any((p) => p.driver == 'matter'))) {
      return c;
    }
    final matter = demoCatalog().brandOf('matter');
    // The list sorts its names itself ([CatalogResponse.names]).
    return matter == null ? c : CatalogResponse([...c.brands, matter]);
  }

  /// iOS (ADR 0102): Apple's MatterSupport sheet finds or scans the camera,
  /// and Camstead's Matter extension hands the window's code to the hub
  /// while it's up. When the extension couldn't reach the hub (nothing was
  /// sent), the code comes back here and goes through the app's own link
  /// ([submitSetupCode]). The name chosen in Apple's sheet renames the
  /// camera. A request that went out unanswered isn't sent again.
  Future<void> pairWithApple() async {
    final a = apple;
    final preset = state.preset;
    if (a == null ||
        preset == null ||
        !preset.setupCode ||
        state.step != AddStep.setupCode ||
        state.appleMatter != AppleMatterSupport.supported) {
      return;
    }
    emit(
      state.copyWith(
        step: AddStep.adding,
        host: '',
        clearFailure: true,
        clearClaim: true,
      ),
    );
    final r = await a.pair(_hub);
    if (isClosed) return;
    switch (r) {
      case ApplePaired(:final camera, :final name):
        var c = camera;
        if (name != null && name != camera.name) {
          final renamed = await _hub.renameCamera(camera.id, name);
          if (isClosed) return;
          if (renamed case Ok(:final value)) c = value;
        }
        emit(state.copyWith(step: AddStep.done, camera: c, added: [c]));
      case ApplePending(:final code, :final name):
        await submitSetupCode(code: code, name: name);
      case AppleFailed(:final failure):
        emit(state.copyWith(step: AddStep.setupCode, failure: failure));
      case AppleCancelled():
        emit(state.copyWith(step: AddStep.setupCode, clearFailure: true));
      case AppleUnknown():
        emit(state.copyWith(step: AddStep.setupCode, failure: noAnswer));
    }
  }

  /// The camera's add went out from Apple's sheet and no answer came.
  static const noAnswer = AppFailure(
    FailureKind.unknown,
    code: 'matter_no_answer',
  );

  /// A Matter setup code as the hub takes it: 11 or 21 digits (spaces and
  /// dashes dropped), or a QR code's `MT:` text; null for anything else.
  static String? setupCodeText(String raw) {
    final s = raw.trim();
    if (s.length > 3 && s.substring(0, 3).toUpperCase() == 'MT:') {
      final body = s.substring(3);
      return RegExp(r'^[0-9A-Z.\-]+$').hasMatch(body) ? 'MT:$body' : null;
    }
    final digits = s.replaceAll(RegExp(r'[\s-]'), '');
    if (!RegExp(r'^\d+$').hasMatch(digits)) return null;
    return digits.length == 11 || digits.length == 21 ? digits : null;
  }

  static const badSetupCode = AppFailure(
    FailureKind.invalidRequest,
    code: 'bad_setup_code',
  );

  /// A HomeKit camera's setup code (ADR 0062), typed or scanned (the
  /// label's `X-HM://` payload); [address] when it wasn't found by
  /// discovery. The hub pairs with it; a bridge answers with its cameras.
  Future<void> submitHomekitCode(
    String code, {
    String address = '',
    String? name,
  }) async {
    final normalized = normalizeSetupCode(code);
    final c = normalized.code;
    if (c == null) {
      emit(state.copyWith(failure: badHomekitCode));
      return;
    }
    final host = state.host ?? cameraAddress(address);
    if (host == null) {
      emit(state.copyWith(failure: _badAddress));
      return;
    }
    final request = AddCameraRequest(
      host: host,
      // The accessory's pairing id, as discovery gave it; the hub finds it
      // by address otherwise.
      username: state.deviceId ?? 'homekit',
      password: c,
      name: name == null || name.trim().isEmpty ? null : name.trim(),
      brand: 'homekit',
    );
    _last = request;
    emit(
      state.copyWith(
        step: AddStep.adding,
        host: host,
        clearFailure: true,
        clearClaim: true,
      ),
    );
    await _add(request, back: AddStep.homekitCode);
  }

  /// What the scanner read on the HomeKit code step: a setup payload pairs
  /// at once; anything else says it isn't one.
  Future<void> scanHomekitCode(String raw, {String address = ''}) async {
    if (state.step != AddStep.homekitCode) return;
    if (normalizeSetupCode(raw).code == null) {
      emit(state.copyWith(failure: badHomekitCode));
      return;
    }
    await submitHomekitCode(raw, address: address);
  }

  /// Typed or scanned text that isn't a HomeKit setup code.
  static const badHomekitCode = AppFailure(
    FailureKind.invalidRequest,
    code: 'homekit_bad_code',
  );

  static const noEmail = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_email',
  );
  static const noPassword = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_password',
  );

  /// Wyze's form (ADR 0070): the developer key's id or the key left empty.
  static const noKey = AppFailure(FailureKind.invalidRequest, code: 'no_key');

  /// Google Nest's form (ADR 0064): a field left empty or not as Google
  /// names it.
  static const noProject = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_project',
  );
  static const noClient = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_client',
  );
  static const noSecret = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_secret',
  );
  static const badSubscription = AppFailure(
    FailureKind.invalidRequest,
    code: 'bad_subscription',
  );
  static const noAddress = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_address',
  );

  /// The code the maker's login sent (`maker_code_needed`, ADR 0060): the
  /// last request again with it.
  Future<void> submitMakerCode(String code) async {
    final last = _last;
    if (last == null) return;
    if (code.trim().isEmpty) {
      // Still the code step: where the code went stays with it.
      emit(
        state.copyWith(
          failure: AppFailure(
            FailureKind.invalidRequest,
            code: _noCode,
            detail: state.failure?.detail,
          ),
        ),
      );
      return;
    }
    emit(state.copyWith(step: AddStep.adding, clearFailure: true));
    final request = last.withMakerCode(code.trim());
    _last = request;
    await _add(request, back: AddStep.preset);
  }

  /// Whether the last request carried a code the maker refused: it asked
  /// for one again.
  bool get makerCodeRefused =>
      _last?.makerCode != null && state.failure?.code == MakerCodeNeeded.code;

  static const _badUrl = AppFailure(
    FailureKind.invalidRequest,
    code: 'bad_url',
  );
  static const _badAddress = AppFailure(
    FailureKind.invalidRequest,
    code: 'bad_address',
  );
  static const _badChannel = AppFailure(
    FailureKind.invalidRequest,
    code: 'bad_channel',
  );
  static const _noKey = AppFailure(FailureKind.invalidRequest, code: 'no_key');
  static const _noCloudPassword = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_cloud_password',
  );
  static const _noAccount = AppFailure(
    FailureKind.invalidRequest,
    code: 'no_account',
  );
  static const _makerCloudOff = AppFailure(
    FailureKind.invalidRequest,
    code: 'maker_cloud_off',
  );
  static const _noCode = 'no_code';

  /// The user name sent with an API key: the hub needs one, the console
  /// reads only the key.
  static const _apiKeyUser = 'api-key';

  /// `host` or `host:port` (its RTSP port), as the hub takes a camera's
  /// address; null for anything else.
  static String? cameraAddress(String raw) {
    final s = raw.trim();
    if (s.isEmpty || s.contains(RegExp(r'[\s/?#@\[\]]'))) return null;
    final parts = s.split(':');
    if (parts.length > 2 || parts.first.isEmpty) return null;
    if (parts.length == 2) {
      final p = int.tryParse(parts[1]);
      if (p == null || p < 1 || p > 65535) return null;
    }
    return s;
  }

  /// "Paste link": any brand, by RTSP link.
  void paste() => emit(state.copyWith(step: AddStep.rtsp, clearFailure: true));

  /// Whether [url] looks like an RTSP link.
  static bool isRtspUrl(String url) {
    final u = Uri.tryParse(url.trim());
    return u != null &&
        (u.scheme == 'rtsp' || u.scheme == 'rtsps') &&
        u.host.isNotEmpty;
  }

  Future<void> submitRtsp({
    required String mainUrl,
    required String username,
    required String password,
    String? subUrl,
    String? name,
  }) async {
    rtspDraft = (
      mainUrl: mainUrl.trim(),
      subUrl: subUrl?.trim() ?? '',
      username: username.trim(),
      name: name?.trim() ?? '',
    );
    final sub = subUrl?.trim() ?? '';
    _typedPassword = password;
    if (!isRtspUrl(mainUrl) || (sub.isNotEmpty && !isRtspUrl(sub))) {
      emit(state.copyWith(step: AddStep.rtsp, failure: _badUrl));
      return;
    }
    // A login inside a link goes to the login's fields (the form moves it
    // as it's pasted; this covers what it didn't see).
    final main = splitLink(mainUrl);
    final small = sub.isEmpty ? null : splitLink(sub);
    var user = username.trim();
    var pass = password;
    final carried = main.hadLogin ? main : small;
    if (carried != null && carried.hadLogin && pass.isEmpty) {
      user = carried.username ?? user;
      pass = carried.password ?? '';
    }
    emit(
      state.copyWith(
        step: AddStep.adding,
        host: Uri.parse(main.url).host,
        clearFailure: true,
      ),
    );
    final r = await _hub.addCamera(
      AddCameraRequest.rtsp(
        mainUrl: main.url,
        subUrl: small?.url,
        username: user,
        password: pass,
        name: name == null || name.trim().isEmpty ? null : name.trim(),
      ),
    );
    if (isClosed) return;
    if (r.isOk) rtspDraft = null;
    emit(
      r.when(
        ok: (camera) =>
            state.copyWith(step: AddStep.done, camera: camera, added: [camera]),
        err: (f) => state.copyWith(step: AddStep.rtsp, failure: f),
      ),
    );
  }

  /// The form the consent step came from: Nest's own client (`oauth`),
  /// or SimpliSafe's email (`signIn`, ADR 0068).
  AddStep get _signInStep =>
      (state.preset?.oauth ?? false) ? AddStep.oauth : AddStep.signIn;

  void back() {
    switch (state.step) {
      case AddStep.channels:
        final homekit = _login?.brand == 'homekit';
        _login = null;
        emit(
          state.copyWith(
            step: homekit
                ? AddStep.homekitCode
                : state.preset == null
                ? AddStep.credentials
                : state.preset!.signIn || state.preset!.consent
                ? AddStep.signIn
                : state.preset!.oauth
                ? AddStep.oauth
                : AddStep.preset,
            clearFailure: true,
            clearDevice: true,
          ),
        );
      case AddStep.code:
        emit(state.copyWith(step: AddStep.signIn, clearFailure: true));
      case AddStep.consent:
        emit(state.copyWith(step: _signInStep, clearFailure: true));
      // A HomeKit camera from a preset goes back to the brand; one found
      // by discovery, to the list (below).
      case AddStep.homekitCode when state.preset != null:
      case AddStep.preset ||
          AddStep.signIn ||
          AddStep.setupCode ||
          AddStep.oauth:
        final several = (state.catalogBrand?.presets.length ?? 0) > 1;
        emit(
          state.copyWith(
            step: several ? AddStep.lines : AddStep.brands,
            clearFailure: true,
          ),
        );
      case AddStep.lines || AddStep.rtsp:
        emit(state.copyWith(step: AddStep.brands, clearFailure: true));
      case AddStep.credentials || AddStep.brands || AddStep.homekitCode:
        emit(
          state.copyWith(
            step: AddStep.choose,
            clearFailure: true,
            clearPreset: true,
          ),
        );
      case _:
    }
  }
}
