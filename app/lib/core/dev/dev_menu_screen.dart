import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Debug-only: component gallery, theme contrast check, demo mode, reset.
/// Keys (`dev.*`) are stable for tests.
class DevMenuScreen extends StatelessWidget {
  const DevMenuScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final sessions = GetIt.I<HubSessions>();
    return Scaffold(
      appBar: CsAppBar(title: Text(l.devMenuTitle)),
      body: ListenableBuilder(
        listenable: sessions,
        builder: (context, _) => ListView(
          padding: CsLayout.inset(
            context,
            const EdgeInsets.all(CsSpace.screen),
          ),
          children: [
            CsGroup(
              children: [
                CsRow(
                  key: const Key('dev.gallery'),
                  icon: CsIconsFill.squaresFour,
                  title: l.devGallery,
                  onTap: () => unawaited(context.push(AppRoutes.devGallery)),
                ),
                CsRow(
                  key: const Key('dev.themes'),
                  icon: CsIconsFill.palette,
                  title: l.devThemes,
                  onTap: () => unawaited(context.push(AppRoutes.devThemes)),
                ),
                CsSwitchRow(
                  key: const Key('dev.demo'),
                  icon: CsIconsFill.sparkle,
                  title: l.devDemoMode,
                  value: sessions.isDemo,
                  onChanged: (on) async {
                    if (on) {
                      await sessions.startDemo();
                    } else {
                      await sessions.leaveDemo();
                    }
                    if (context.mounted) {
                      context.go(
                        sessions.hasHub ? AppRoutes.cameras : AppRoutes.welcome,
                      );
                    }
                  },
                ),
              ],
            ),
            const SizedBox(height: CsSpace.s24),
            CsButton.destructive(
              key: const Key('dev.reset'),
              label: l.devReset,
              onPressed: () async {
                final themes = context.read<ThemeCubit>();
                await sessions.forgetAll();
                await GetIt.I<LocalPrefs>().clearAll();
                await themes.reset();
                if (!context.mounted) return;
                CsToast.show(
                  context,
                  l.devResetDone,
                  kind: CsToastKind.success,
                );
                context.go(AppRoutes.welcome);
              },
            ),
          ],
        ),
      ),
    );
  }
}
