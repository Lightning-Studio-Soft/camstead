import 'dart:async';

import 'package:camstead/core/app_info/app_info.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/dev/dev_menu_trigger.dart';
import 'package:camstead/core/legal/legal.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// Version (7 taps open the dev menu), the website's privacy policy, terms
/// and support, and licenses (packages, fonts, icons).
class AboutScreen extends StatelessWidget {
  const AboutScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final info = GetIt.I<AppInfo>();
    return Scaffold(
      appBar: CsAppBar(title: Text(l.settingsAbout)),
      body: ListView(
        padding: CsLayout.inset(
          context,
          const EdgeInsets.fromLTRB(
            CsSpace.screen,
            CsSpace.s24,
            CsSpace.screen,
            CsSpace.s40,
          ),
        ),
        children: [
          Center(
            child: Container(
              width: 88,
              height: 88,
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topLeft,
                  end: Alignment.bottomRight,
                  colors: [
                    Color.lerp(t.colors.primary, t.colors.surfaceRaised, 0.2)!,
                    t.colors.primary,
                  ],
                ),
                borderRadius: BorderRadius.circular(t.radii.card * 1.2),
                boxShadow: t.shadowSoft,
              ),
              // The app icon's mark, tinted like the rest of the theme.
              child: Center(
                child: Image.asset(
                  'assets/brand/mark.png',
                  key: const Key('about.mark'),
                  width: 56,
                  height: 56,
                  color: t.colors.onPrimary,
                ),
              ),
            ),
          ),
          const SizedBox(height: CsSpace.s16),
          Text(l.appName, style: t.text.title, textAlign: TextAlign.center),
          const SizedBox(height: CsSpace.s4),
          DevMenuTrigger(
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: CsSpace.s8),
              child: Text(
                l.settingsVersionValue(info.version, info.build),
                key: const Key('about.version'),
                style: t.text.caption,
                textAlign: TextAlign.center,
              ),
            ),
          ),
          Text(
            copyrightNotice,
            key: const Key('about.copyright'),
            style: t.text.caption,
            textAlign: TextAlign.center,
          ),
          Text(
            l.settingsOpenSource,
            style: t.text.caption,
            textAlign: TextAlign.center,
          ),
          const SizedBox(height: CsSpace.s24),
          CsGroup(
            children: [
              CsRow(
                key: const Key('about.privacy'),
                icon: CsIconsFill.shieldCheck,
                title: l.settingsPrivacy,
                onTap: () => unawaited(Links.open(SiteLinks.privacy)),
              ),
              CsRow(
                key: const Key('about.terms'),
                icon: CsIconsFill.fileText,
                title: l.settingsTerms,
                onTap: () => unawaited(Links.open(SiteLinks.terms)),
              ),
              CsRow(
                key: const Key('about.support'),
                icon: CsIconsFill.lifebuoy,
                title: l.settingsSupport,
                onTap: () => unawaited(Links.open(SiteLinks.support)),
              ),
              CsRow(
                key: const Key('about.source'),
                icon: CsIconsFill.code,
                title: l.settingsSourceCode,
                onTap: () => unawaited(Links.open(SiteLinks.source)),
              ),
              CsRow(
                key: const Key('about.licenses'),
                icon: CsIconsFill.scroll,
                title: l.settingsLicenses,
                onTap: () => showLicensePage(
                  context: context,
                  applicationName: l.appName,
                  applicationVersion: info.version,
                  applicationLegalese: copyrightNotice,
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
