import 'dart:io';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/doorbell/presentation/widgets/ring_banner.dart';
import 'package:flutter/material.dart';

import '../helpers/themed.dart';

/// The in-app ring sheet (ADR 0023) over a page: a ring with what the
/// demo's Front Door sees, and one in quiet hours before its picture came.
void main() {
  final picture = File('assets/demo/door_person.png').readAsBytesSync();

  Widget page(Widget sheet) => Builder(
    builder: (context) => Scaffold(
      body: Stack(
        children: [
          Center(child: Text('Cameras', style: context.cs.text.title)),
          // Where RingHost puts it: at the bottom, above the safe area.
          Positioned(
            bottom: 0,
            left: 0,
            right: 0,
            child: SafeArea(
              top: false,
              child: Padding(
                padding: const EdgeInsets.fromLTRB(
                  CsSpace.s12,
                  0,
                  CsSpace.s12,
                  CsSpace.s12,
                ),
                child: sheet,
              ),
            ),
          ),
        ],
      ),
    ),
  );

  screenGolden(
    'ring sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 600),
      page(
        RingBanner(
          cameraName: 'Front Door',
          picture: picture,
          onAnswer: () {},
          onDismiss: () {},
        ),
      ),
    ),
  );

  screenGolden(
    'ring sheet quiet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 600),
      page(
        RingBanner(
          cameraName: 'Front Door',
          quiet: true,
          onAnswer: () {},
          onDismiss: () {},
        ),
      ),
    ),
  );
}
