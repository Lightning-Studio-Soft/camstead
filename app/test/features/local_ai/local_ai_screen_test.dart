import 'dart:async';

import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/features/local_ai/presentation/cubit/local_ai_cubit.dart';
import 'package:camstead/features/local_ai/presentation/screens/local_ai_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

void main() {
  testWidgets('the owner turns smart search on from the AI page', (
    tester,
  ) async {
    final hub = fakeHub();
    await tester.pumpWidget(
      phone(
        spec: BuiltinPalettes.lagoon,
        scale: 1,
        BlocProvider(
          create: (_) {
            final cubit = LocalAiCubit(hub);
            unawaited(cubit.load());
            return cubit;
          },
          child: LocalAiView(hub: hub),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('155 MB download'), findsOneWidget);

    await tester.tap(find.byKey(const Key('localAi.search')));
    await tester.pumpAndSettle();
    expect(hub.aiWrites, [const AiPatch(search: true)]);
    expect(find.text('Find events by what they show'), findsOneWidget);
  });
}
