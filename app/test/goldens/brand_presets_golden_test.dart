import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_ready.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Add camera → Other camera (ADR 0052): the brand list, a search, a
/// brand's lines, a recorder's form with its setup line, channel and
/// lockout, a link brand's form, and a failure.
class _Seeded extends AddCameraCubit {
  _Seeded(AddCameraState s) : super(fakeHub()) {
    emit(s);
  }
}

void main() {
  final catalog = demoCatalog();
  final hikvision = catalog.brands.firstWhere((b) => b.name == 'Hikvision');
  AddCameraState at(
    AddStep step, {
    String query = '',
    String? preset,
    String? host,
    AppFailure? failure,
  }) {
    final p = preset == null ? null : catalog.preset(preset);
    final brand = p == null ? null : catalog.brandOf(p.id);
    return AddCameraState(
      step: step,
      catalog: catalog,
      query: query,
      host: host,
      failure: failure,
      catalogBrand: step == AddStep.lines ? hikvision : brand,
      brandLabel: step == AddStep.lines ? 'Hikvision' : brand?.name,
      preset: p,
    );
  }

  void golden(
    String name,
    AddCameraState state, {
    Size size = const Size(390, 900),
  }) => screenGolden(
    name,
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: size,
      providers: [BlocProvider<AddCameraCubit>(create: (_) => _Seeded(state))],
      const AddCameraView(),
    ),
  );

  golden('add camera brands', at(AddStep.brands));
  // Tablets and desktops (ADR 0108): the brands on the left, a brand's
  // form beside them (one pane on a portrait tablet at 2× text).
  void wideAdd(String name, AddCameraState state) => wideGolden(
    name,
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      providers: [BlocProvider<AddCameraCubit>(create: (_) => _Seeded(state))],
      const AddCameraView(),
    ),
  );
  wideAdd('add camera', at(AddStep.brands));
  wideAdd(
    'add camera form',
    at(AddStep.preset, preset: 'hikvision-nvr', host: '192.168.1.64'),
  );
  golden('add camera brand search', at(AddStep.brands, query: 'hi'));
  // A camera of any brand, by what it speaks (v1 final pass, Linux).
  golden('add camera brand search onvif', at(AddStep.brands, query: 'onvif'));
  golden('add camera brand lines', at(AddStep.lines));
  // A Tapo found on the network (the real Tapo test, 2026-12-05): its
  // Camera Account, no admin, and the guide beside it.
  golden(
    'add camera tapo login',
    AddCameraState(
      step: AddStep.credentials,
      catalog: catalog,
      host: '192.168.1.70',
      brand: 'onvif',
      brandLabel: 'TP-Link Tapo',
      foundPreset: 'tapo',
    ),
  );
  golden(
    'add camera preset recorder',
    at(AddStep.preset, preset: 'hikvision-nvr', host: '192.168.1.64'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera preset link',
    at(AddStep.preset, preset: 'unifi-protect-link'),
    size: const Size(390, 1000),
  );
  // A UniFi console's address and its API key, no user (ADR 0056).
  golden(
    'add camera preset api key',
    at(AddStep.preset, preset: 'unifi-protect', host: '192.168.1.1'),
    size: const Size(390, 1000),
  );
  // ADR 0060: the maker's account and the opt-in, off until switched on;
  // then the code the maker sent.
  golden(
    'add camera preset maker cloud',
    at(AddStep.preset, preset: 'xiaomi', host: '192.168.1.40'),
    size: const Size(390, 1100),
  );
  golden(
    'add camera preset maker code',
    at(
      AddStep.preset,
      preset: 'xiaomi',
      failure: const AppFailure(
        FailureKind.unknown,
        code: 'maker_code_needed',
        status: 409,
        detail: MakerCodeNeeded(sentTo: 's***@example.com'),
      ),
    ),
    size: const Size(390, 700),
  );
  // Tapo (ADR 0059): the Camera Account and the TP-Link password beside it.
  golden(
    'add camera preset no stream',
    at(
      AddStep.preset,
      preset: 'tapo',
      host: '192.168.1.30',
      failure: const AppFailure(
        FailureKind.unknown,
        code: 'no_stream',
        status: 409,
      ),
    ),
    size: const Size(390, 1150),
  );
  // Tapo battery cameras and hubs: the TP-Link password alone, refused.
  golden(
    'add camera preset cloud password',
    at(
      AddStep.preset,
      preset: 'tapo-battery',
      host: '192.168.1.40',
      failure: const AppFailure(
        FailureKind.cameraAuthFailed,
        code: 'camera_auth_failed',
      ),
    ),
    size: const Size(390, 1000),
  );

  // "Get it ready" (the sheet a brand opens before its form): Tapo, whose
  // page matches (both menu paths, "Open guide"), Imou, whose page is only
  // general (steps, no link), and Reolink, where Camstead does the setup.
  void ready(String name, String brand, {bool setsUp = false}) => screenGolden(
    name,
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      Align(
        alignment: Alignment.bottomCenter,
        child: BottomSheet(
          onClosing: () {},
          enableDrag: false,
          showDragHandle: true,
          builder: (context) => CsSheet(
            title: context.l10n.brandPresetsReadyTitle,
            scrollable: true,
            child: BrandReadySheet(
              brand: brand,
              ready: catalog.brands.firstWhere((b) => b.name == brand).ready!,
              camsteadSetsUp: setsUp,
            ),
          ),
        ),
      ),
    ),
  );
  ready('add camera ready', 'TP-Link Tapo');
  ready('add camera ready no link', 'Imou');
  ready('add camera ready reolink', 'Reolink', setsUp: true);
}
