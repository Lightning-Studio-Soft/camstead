import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/l10n/l10n.dart';

/// The local AI's one name (ADR 0113), the same in Settings, on its page
/// and in a camera's Detection sheet: "AI on this hub", and in Phone only
/// "AI on this phone" or "AI on this computer", as Settings names the hub
/// itself there (This phone, This computer). A computer that is the home's
/// hub (Use as hub) is the hub, as its Settings row says.
String localAiName(AppLocalizations l) => !phoneOnlyActive()
    ? l.localAiTitle
    : PlatformCaps.current.desktop
    ? l.localAiTitleComputer
    : l.localAiTitlePhone;

/// Where it runs, under the same rule as [localAiName].
String localAiNotice(AppLocalizations l) => !phoneOnlyActive()
    ? l.localAiNotice
    : PlatformCaps.current.desktop
    ? l.localAiNoticeComputer
    : l.localAiNoticePhone;
